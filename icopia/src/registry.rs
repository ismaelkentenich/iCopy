//! Persistent registry (SQLite at <dest>\.icopia\registro.db).
use crate::criteria::InventoryRow;
use crate::layout;
use crate::model::{IcloudAlbum, IcloudAsset, PartKind, PERSONAL_LIBRARY};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

pub struct Registry {
    con: Connection,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartJob {
    pub asset_id: String,
    pub kind: PartKind,
    pub base_name: String,
    pub date: String,
    pub extension: String,
    pub size: u64,
    /// Checksum provided by Apple; together with size, identifies `.part` content.
    pub checksum: String,
    pub url: String,
    pub path: Option<String>,
    /// SHA-256 of the verified `.part` just before renaming; used to adopt an existing final file.
    pub pending_sha: Option<String>,
    /// `pending_sha` is from an atypical-structure file confirmed by double download.
    pub atypical_structure: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedPart {
    pub asset_id: String,
    pub kind: PartKind,
    pub path: String,
    pub size: u64,
    pub extension: String,
    pub sha256: String,
    /// Non-standard structure in iCloud, confirmed by double download: reverified by size & SHA-256 only.
    pub atypical_structure: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub asset_id: String,
    pub base_name: String,
    pub date: String,
    pub parts: Vec<SavedPart>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReleaseCandidates {
    pub candidates: Vec<Candidate>,
    /// Releasable items not yet completely copied and verified.
    pub unverified: u64,
    /// Items with data in iCloud that icopia does not know how to copy: never proposed.
    pub non_releasable: u64,
    /// Copied and verified, but not in the second copy yet (only counted when it is required).
    pub no_second_copy: u64,
    /// Hidden photos left out because the user keeps them in iCloud.
    pub kept_hidden: u64,
}

/// Which items "Free up space" may consider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Eligible {
    /// Only those that are also recorded in the second copy.
    pub second_copy: bool,
    /// Never the hidden ones.
    pub keep_hidden: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub assets: u64,
    pub complete_assets: u64,
    pub parts: u64,
    pub verified: u64,
    pub pending: u64,
    pub with_error: u64,
    pub total_bytes: u64,
    pub verified_bytes: u64,
    pub deleted_icloud: u64,
    /// Verified with atypical structure (confirmed by double download).
    pub atypical_structure: u64,
}

/// Displayed by the tray: a lightweight query so it can be repeated every second.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    pub parts: u64,
    pub verified: u64,
    pub with_error: u64,
    pub total_bytes: u64,
    pub verified_bytes: u64,
    /// End timestamp of the last complete iCloud listing (unix).
    pub last_listing: Option<i64>,
}

/// Capture period (`YYYY-MM`) discovered in the latest iCloud listing for the active account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeriodAvailability {
    pub year: i32,
    pub month: u8,
    pub total: u64,
    pub pending: u64,
}

/// Summary of a past iCloud deletion session (restorable within Apple's 30-day window).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteSession {
    pub session: String,
    pub deleted_at: String,
    pub items: u64,
    pub bytes: u64,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta(clave TEXT PRIMARY KEY, valor TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS assets(
  id TEXT PRIMARY KEY,
  biblioteca TEXT NOT NULL,
  nombre_base TEXT NOT NULL,
  fecha TEXT NOT NULL,
  fecha_unix INTEGER NOT NULL,
  mes TEXT NOT NULL,
  visto_en_lista INTEGER NOT NULL,
  borrado_icloud TEXT,
  liberable INTEGER NOT NULL DEFAULT 1,
  agregado_unix INTEGER
);
CREATE TABLE IF NOT EXISTS partes(
  asset_id TEXT NOT NULL REFERENCES assets(id),
  tipo TEXT NOT NULL,
  extension TEXT NOT NULL,
  tamano INTEGER NOT NULL,
  checksum_apple TEXT NOT NULL,
  url TEXT NOT NULL,
  ruta TEXT,
  ruta_clave TEXT UNIQUE,
  estado TEXT NOT NULL DEFAULT 'pendiente',
  sha256 TEXT,
  intentos INTEGER NOT NULL DEFAULT 0,
  proximo_intento INTEGER NOT NULL DEFAULT 0,
  ultimo_error TEXT,
  sha_pendiente TEXT,
  estructura_atipica INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(asset_id, tipo)
);
CREATE TABLE IF NOT EXISTS segunda_copia(
  asset_id TEXT NOT NULL,
  tipo TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  PRIMARY KEY(asset_id, tipo)
);
CREATE TABLE IF NOT EXISTS albumes(id TEXT PRIMARY KEY, nombre TEXT NOT NULL, biblioteca TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS album_assets(
  album_id TEXT NOT NULL,
  asset_id TEXT NOT NULL,
  PRIMARY KEY(album_id, asset_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS partes_estado ON partes(estado, proximo_intento);
CREATE INDEX IF NOT EXISTS partes_estado_tamano ON partes(estado, tamano);
CREATE TABLE IF NOT EXISTS progreso_cache(
  id INTEGER PRIMARY KEY CHECK(id = 1),
  parts INTEGER NOT NULL,
  verified INTEGER NOT NULL,
  with_error INTEGER NOT NULL,
  total_bytes INTEGER NOT NULL,
  verified_bytes INTEGER NOT NULL
);
INSERT OR IGNORE INTO progreso_cache(id, parts, verified, with_error, total_bytes, verified_bytes)
SELECT 1,
       COUNT(*),
       COALESCE(SUM(estado = 'verificado'), 0),
       COALESCE(SUM(estado = 'error'), 0),
       COALESCE(SUM(tamano), 0),
       COALESCE(SUM(CASE WHEN estado = 'verificado' THEN tamano ELSE 0 END), 0)
FROM partes;
CREATE TRIGGER IF NOT EXISTS partes_ai_prog AFTER INSERT ON partes BEGIN
  UPDATE progreso_cache SET
    parts = parts + 1,
    verified = verified + (NEW.estado = 'verificado'),
    with_error = with_error + (NEW.estado = 'error'),
    total_bytes = total_bytes + NEW.tamano,
    verified_bytes = verified_bytes + CASE WHEN NEW.estado = 'verificado' THEN NEW.tamano ELSE 0 END
  WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS partes_ad_prog AFTER DELETE ON partes BEGIN
  UPDATE progreso_cache SET
    parts = parts - 1,
    verified = verified - (OLD.estado = 'verificado'),
    with_error = with_error - (OLD.estado = 'error'),
    total_bytes = total_bytes - OLD.tamano,
    verified_bytes = verified_bytes - CASE WHEN OLD.estado = 'verificado' THEN OLD.tamano ELSE 0 END
  WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS partes_au_prog AFTER UPDATE OF estado, tamano ON partes BEGIN
  UPDATE progreso_cache SET
    verified = verified - (OLD.estado = 'verificado') + (NEW.estado = 'verificado'),
    with_error = with_error - (OLD.estado = 'error') + (NEW.estado = 'error'),
    total_bytes = total_bytes - OLD.tamano + NEW.tamano,
    verified_bytes = verified_bytes
      - CASE WHEN OLD.estado = 'verificado' THEN OLD.tamano ELSE 0 END
      + CASE WHEN NEW.estado = 'verificado' THEN NEW.tamano ELSE 0 END
  WHERE id = 1;
END;
"#;

// A change in size, extension, or checksum means the file in iCloud changed (e.g. a new edit).
// An expired-link failure is not the asset's fault: when a fresh link arrives it is forgiven
// (attempts, wait, and 'error' state). Older versions counted them as failures and penalized thousands of parts.
// Same for "JPEG sin marcador de fin": false positive of older verification (JPEG with trailing bytes after EOI).
// And for any "incomplete or damaged file" (structure): now confirmed by double download.
const UPSERT_PART: &str = r#"
INSERT INTO partes(asset_id, tipo, extension, tamano, checksum_apple, url) VALUES(?1, ?2, ?3, ?4, ?5, ?6)
ON CONFLICT(asset_id, tipo) DO UPDATE SET
  url = excluded.url,
  checksum_apple = excluded.checksum_apple,
  estado = CASE WHEN partes.tamano <> excluded.tamano OR partes.extension <> excluded.extension OR partes.checksum_apple <> excluded.checksum_apple THEN 'pendiente'
    WHEN partes.estado = 'error' AND (
      partes.ultimo_error LIKE 'enlace de descarga caducado%' OR partes.ultimo_error LIKE 'download link expired%'
      OR partes.ultimo_error LIKE '%JPEG sin marcador de fin%'
      OR partes.ultimo_error LIKE '%archivo incompleto o dañado%' OR partes.ultimo_error LIKE '%incomplete or damaged file%'
    ) THEN 'pendiente' ELSE partes.estado END,
  sha256 = CASE WHEN partes.tamano <> excluded.tamano OR partes.extension <> excluded.extension OR partes.checksum_apple <> excluded.checksum_apple THEN NULL ELSE partes.sha256 END,
  intentos = CASE WHEN partes.tamano <> excluded.tamano OR partes.extension <> excluded.extension OR partes.checksum_apple <> excluded.checksum_apple THEN 0
    WHEN (
      partes.ultimo_error LIKE 'enlace de descarga caducado%' OR partes.ultimo_error LIKE 'download link expired%'
      OR partes.ultimo_error LIKE '%JPEG sin marcador de fin%'
      OR partes.ultimo_error LIKE '%archivo incompleto o dañado%' OR partes.ultimo_error LIKE '%incomplete or damaged file%'
    ) THEN 0 ELSE partes.intentos END,
  proximo_intento = CASE WHEN partes.tamano <> excluded.tamano OR partes.extension <> excluded.extension OR partes.checksum_apple <> excluded.checksum_apple THEN 0
    WHEN (
      partes.ultimo_error LIKE 'enlace de descarga caducado%' OR partes.ultimo_error LIKE 'download link expired%'
      OR partes.ultimo_error LIKE '%JPEG sin marcador de fin%'
      OR partes.ultimo_error LIKE '%archivo incompleto o dañado%' OR partes.ultimo_error LIKE '%incomplete or damaged file%'
    ) THEN 0 ELSE partes.proximo_intento END,
  ultimo_error = CASE WHEN (
      partes.ultimo_error LIKE 'enlace de descarga caducado%' OR partes.ultimo_error LIKE 'download link expired%'
      OR partes.ultimo_error LIKE '%JPEG sin marcador de fin%'
      OR partes.ultimo_error LIKE '%archivo incompleto o dañado%' OR partes.ultimo_error LIKE '%incomplete or damaged file%'
    ) THEN NULL ELSE partes.ultimo_error END,
  sha_pendiente = CASE WHEN partes.tamano <> excluded.tamano OR partes.extension <> excluded.extension OR partes.checksum_apple <> excluded.checksum_apple THEN NULL ELSE partes.sha_pendiente END,
  estructura_atipica = CASE WHEN partes.tamano <> excluded.tamano OR partes.extension <> excluded.extension OR partes.checksum_apple <> excluded.checksum_apple THEN 0 ELSE partes.estructura_atipica END,
  ruta = CASE WHEN partes.extension <> excluded.extension THEN NULL ELSE partes.ruta END,
  ruta_clave = CASE WHEN partes.extension <> excluded.extension THEN NULL ELSE partes.ruta_clave END,
  tamano = excluded.tamano,
  extension = excluded.extension
"#;

/// Capture year filter: ?4 is a JSON list of years, or NULL for all.
const IN_YEARS: &str = "(?4 IS NULL OR CAST(substr(a.fecha, 1, 4) AS INTEGER) IN (SELECT value FROM json_each(?4)))";
/// Capture year-month filter: ?4 is a JSON list of "YYYY-MM" strings.
const IN_MONTHS: &str = "(substr(a.fecha, 1, 7) IN (SELECT value FROM json_each(?4)))";
const NOT_IN_MONTHS: &str = "(substr(a.fecha, 1, 7) NOT IN (SELECT value FROM json_each(?4)))";
const VIDEO_PRED_SQL: &str = "EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND p.tipo = 'original' AND lower(p.extension) IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv'))";
const PHOTO_PRED_SQL: &str = "NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND p.tipo = 'original' AND lower(p.extension) IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv'))";
const ALL_ELIGIBLE_SQL: &str = "(?4 IS NULL)";
const VIDEOS_ONLY_SQL: &str = "(?4 IS NULL AND EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND p.tipo = 'original' AND lower(p.extension) IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv')))";
const PHOTOS_ONLY_SQL: &str = "(?4 IS NULL AND NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND p.tipo = 'original' AND lower(p.extension) IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv')))";

/// Present when hidden photos are not to be downloaded (see `set_skip_hidden`).
const SKIP_HIDDEN_KEY: &str = "sin_ocultas";
/// Asset `a` is not a hidden photo left out by choice.
const NOT_SKIPPED: &str = "(a.oculto = 0 OR NOT EXISTS(SELECT 1 FROM meta WHERE clave = 'sin_ocultas'))";
/// Assets with something left to copy. Reads only those, through the index on `estado`.
const INCOMPLETE: &str = "(SELECT asset_id FROM partes WHERE estado < 'verificado' OR estado > 'verificado')";

const IN_LAST_LIST: &str = "a.visto_en_lista = CAST((SELECT valor FROM meta WHERE clave = 'marca_lista') AS INTEGER)";

/// Every part of asset `a` is recorded in the second copy with the same content.
const IN_SECOND_COPY: &str = "NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND NOT EXISTS(
    SELECT 1 FROM segunda_copia s WHERE s.asset_id = p.asset_id AND s.sha256 = p.sha256
      AND s.tipo = CASE p.tipo WHEN 'alternativa' THEN 'alternative' WHEN 'editada' THEN 'edited' ELSE p.tipo END))";

const JOB_COLUMNS: &str =
    "p.asset_id, p.tipo, a.nombre_base, a.fecha, p.extension, p.tamano, p.url, p.ruta, p.sha_pendiente, p.checksum_apple, p.estructura_atipica";

fn job_from_row(r: &rusqlite::Row) -> rusqlite::Result<PartJob> {
    Ok(PartJob {
        asset_id: r.get(0)?,
        kind: kind_from(r.get(1)?),
        base_name: r.get(2)?,
        date: r.get(3)?,
        extension: r.get(4)?,
        size: r.get::<_, i64>(5)? as u64,
        url: r.get(6)?,
        path: r.get(7)?,
        pending_sha: r.get(8)?,
        checksum: r.get(9)?,
        atypical_structure: r.get::<_, i64>(10)? != 0,
    })
}

/// (state, wait seconds) after `attempts` consecutive failures.
pub fn retry_backoff(attempts: u32) -> (&'static str, i64) {
    const WAITS: [i64; 9] = [5, 30, 120, 300, 600, 1200, 1800, 3600, 3600];
    if attempts >= 10 {
        ("error", 6 * 3600)
    } else {
        ("pendiente", WAITS[(attempts.max(1) - 1) as usize])
    }
}

/// Migration: adds the column if an older database lacks it.
fn ensure_column(con: &Connection, table: &str, column: &str, definition: &str) -> Result<()> {
    let exists: bool = con
        .prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"))?
        .exists(params![column])?;
    if !exists {
        con.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"))?;
    }
    Ok(())
}

/// Migration: up to 0.3.0, edited and alternative versions were stored under Spanish names. Left like that,
/// the next listing would register them again under the current ones and download them all twice.
fn rename_part_kinds(con: &Connection) -> Result<()> {
    if con.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? >= 1 {
        return Ok(());
    }
    // If both exist (an unreleased version already listed them again), the verified one stays. No file is touched.
    const NEW: &str = "CASE tipo WHEN 'editada' THEN 'edited' ELSE 'alternative' END";
    con.execute_batch(&format!(
        "BEGIN IMMEDIATE;
         DELETE FROM partes WHERE tipo IN ('editada', 'alternativa') AND EXISTS(
           SELECT 1 FROM partes n WHERE n.asset_id = partes.asset_id
             AND n.tipo = CASE partes.tipo WHEN 'editada' THEN 'edited' ELSE 'alternative' END
             AND (n.estado = 'verificado' OR partes.estado <> 'verificado'));
         DELETE FROM partes WHERE (tipo = 'edited' AND EXISTS(SELECT 1 FROM partes v WHERE v.asset_id = partes.asset_id AND v.tipo = 'editada'))
           OR (tipo = 'alternative' AND EXISTS(SELECT 1 FROM partes v WHERE v.asset_id = partes.asset_id AND v.tipo = 'alternativa'));
         UPDATE partes SET tipo = {NEW} WHERE tipo IN ('editada', 'alternativa');
         PRAGMA user_version = 1;
         COMMIT;"
    ))?;
    Ok(())
}

fn kind_from(s: String) -> PartKind {
    // Support legacy Spanish 'alternativa'/'editada' values in existing SQLite DBs.
    match s.as_str() {
        "alternativa" => PartKind::Alternative,
        "editada" => PartKind::Edited,
        _ => PartKind::parse(&s).unwrap_or(PartKind::Original),
    }
}

/// Keyset cursor for streaming pending parts in bounded batches without loading all URLs into RAM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCursor {
    pub fecha_unix: i64,
    pub asset_id: String,
    pub tipo_rank: i64,
}

const TIPO_RANK_SQL: &str =
    "CASE p.tipo WHEN 'original' THEN 0 WHEN 'live' THEN 1 WHEN 'alternative' THEN 2 WHEN 'alternativa' THEN 2 ELSE 3 END";

fn media_filter_sql(media: crate::config::MediaFilter) -> &'static str {
    match media {
        crate::config::MediaFilter::All => "1 = 1",
        crate::config::MediaFilter::PhotosOnly => {
            "p.tipo <> 'live' AND lower(p.extension) NOT IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv')"
        }
        crate::config::MediaFilter::VideosOnly => {
            "(p.tipo = 'live' OR lower(p.extension) IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv'))"
        }
        crate::config::MediaFilter::SkipLiveMov => "p.tipo <> 'live'",
    }
}

fn periods_to_json(periods: Option<&BTreeSet<(i32, u8)>>) -> Option<String> {
    periods.map(|set| {
        let ym: Vec<String> = set.iter().map(|(y, m)| format!("{y:04}-{m:02}")).collect();
        serde_json::to_string(&ym).expect("periods as JSON")
    })
}

impl Registry {
    pub fn open(path: &Path) -> Result<Registry> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        let con = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        con.busy_timeout(Duration::from_secs(30))?;
        // journal_mode returns a row: run with query_row to avoid "Execute returned results".
        con.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
        con.execute_batch("PRAGMA synchronous=FULL;")?;
        Self::with_schema(con)
    }

    /// Read-only without touching the schema: for querying while the engine writes (WAL).
    pub fn open_readonly(path: &Path) -> Result<Registry> {
        let con = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .with_context(|| format!("opening {}", path.display()))?;
        con.busy_timeout(Duration::from_secs(1))?;
        Ok(Registry { con })
    }

    pub fn in_memory() -> Result<Registry> {
        Self::with_schema(Connection::open_in_memory()?)
    }

    fn with_schema(con: Connection) -> Result<Registry> {
        con.execute_batch(SCHEMA)?;
        ensure_column(&con, "partes", "sha_pendiente", "TEXT")?;
        ensure_column(&con, "assets", "liberable", "INTEGER NOT NULL DEFAULT 1")?;
        ensure_column(&con, "assets", "agregado_unix", "INTEGER")?;
        ensure_column(&con, "partes", "estructura_atipica", "INTEGER NOT NULL DEFAULT 0")?;
        ensure_column(&con, "assets", "favorito", "INTEGER NOT NULL DEFAULT 0")?;
        ensure_column(&con, "assets", "oculto", "INTEGER NOT NULL DEFAULT 0")?;
        // Found on disk without proof that it is identical to iCloud's: never released from there.
        ensure_column(&con, "partes", "sin_prueba", "INTEGER NOT NULL DEFAULT 0")?;
        // Release session in which it was deleted: used to restore it as a whole.
        ensure_column(&con, "assets", "sesion_borrado", "TEXT")?;
        con.execute_batch("CREATE INDEX IF NOT EXISTS assets_ocultos ON assets(id) WHERE oculto = 1;")?;
        rename_part_kinds(&con)?;
        Ok(Registry { con })
    }

    pub fn upsert_asset(&mut self, a: &IcloudAsset, mark: i64) -> Result<()> {
        let f = layout::parse_date(&a.date).with_context(|| format!("invalid date in {}", a.id))?;
        let added = a.added_date.as_deref().and_then(|t| layout::parse_date(t).ok()).map(|f| f.timestamp()).unwrap_or(f.timestamp());
        let tx = self.con.transaction()?;
        tx.execute(
            "INSERT INTO assets(id, biblioteca, nombre_base, fecha, fecha_unix, mes, visto_en_lista, liberable, agregado_unix, favorito, oculto)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET biblioteca = excluded.biblioteca, nombre_base = excluded.nombre_base,
               fecha = excluded.fecha, fecha_unix = excluded.fecha_unix, mes = excluded.mes,
               visto_en_lista = excluded.visto_en_lista, borrado_icloud = NULL, liberable = excluded.liberable,
               agregado_unix = excluded.agregado_unix, favorito = excluded.favorito, oculto = excluded.oculto",
            params![a.id, a.library, a.base_name, a.date, f.timestamp(), layout::month_key(&f), mark, a.releasable, added, a.favorite, a.hidden],
        )?;
        for p in &a.parts {
            tx.execute(UPSERT_PART, params![a.id, p.kind.as_str(), p.extension, p.size as i64, p.checksum, p.url])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn save_list_mark(&mut self, mark: i64) -> Result<()> {
        self.con.execute(
            "INSERT INTO meta(clave, valor) VALUES('marca_lista', ?1) ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
            params![mark.to_string()],
        )?;
        Ok(())
    }

    /// Free-form value in `meta` table (single statement: short transaction, WAL-friendly).
    pub fn save_meta(&mut self, key: &str, value: &str) -> Result<()> {
        self.con.execute(
            "INSERT INTO meta(clave, valor) VALUES(?1, ?2) ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn read_meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self.con.query_row("SELECT valor FROM meta WHERE clave = ?1", params![key], |r| r.get(0)).optional()?)
    }

    /// Hidden photos not yet saved stop (or start again) counting as pending, here and for whoever reads
    /// this registry. Those already saved stay as they are.
    pub fn set_skip_hidden(&mut self, skip: bool) -> Result<()> {
        if self.read_meta(SKIP_HIDDEN_KEY)?.is_some() == skip {
            return Ok(());
        }
        if skip {
            self.save_meta(SKIP_HIDDEN_KEY, "1")
        } else {
            self.delete_meta(SKIP_HIDDEN_KEY)
        }
    }

    pub fn delete_meta(&mut self, key: &str) -> Result<()> {
        self.con.execute("DELETE FROM meta WHERE clave = ?1", params![key])?;
        Ok(())
    }

    pub fn list_mark(&self) -> Result<Option<i64>> {
        let v: Option<String> = self
            .con
            .query_row("SELECT valor FROM meta WHERE clave = 'marca_lista'", [], |r| r.get(0))
            .optional()?;
        Ok(v.and_then(|s| s.parse().ok()))
    }

    /// Parts to copy from assets present in the last listing, oldest to newest.
    pub fn pending_parts(&self, now: i64, month: Option<&str>) -> Result<Vec<PartJob>> {
        self.pending_parts_in(now, month, None)
    }

    /// Like `pending_parts`, optionally restricted to specific `(year, month)` capture periods.
    pub fn pending_parts_in(&self, now: i64, month: Option<&str>, periods: Option<&BTreeSet<(i32, u8)>>) -> Result<Vec<PartJob>> {
        self.pending_parts_filtered(now, month, periods, crate::config::MediaFilter::All)
    }

    /// Every part without a verified file, including the hidden photos left out by choice: to recognize
    /// files that are already in the folder.
    pub fn unverified_parts(&self) -> Result<Vec<PartJob>> {
        self.pending_where(i64::MAX, None, None, "1 = 1", "1 = 1")
    }

        /// Like `pending_parts_in`, also applying a `MediaFilter` (photos only, videos only, skip Live MOV).
    /// Lightweight `(count, total_bytes)` of pending parts matching the round filters, without allocating `PartJob`s.
    pub fn pending_parts_stats(
        &self,
        now: i64,
        month: Option<&str>,
        periods: Option<&BTreeSet<(i32, u8)>>,
        media: crate::config::MediaFilter,
    ) -> Result<(usize, u64)> {
        let periods_json = periods_to_json(periods);
        let media_sql = media_filter_sql(media);
        let sql = format!(
            "SELECT COUNT(*), COALESCE(SUM(p.tamano), 0)
             FROM partes p JOIN assets a ON a.id = p.asset_id
             WHERE p.estado <> 'verificado' AND p.proximo_intento <= ?1 AND a.borrado_icloud IS NULL
               AND {IN_LAST_LIST} AND (?2 IS NULL OR a.mes = ?2)
               AND (?3 IS NULL OR substr(a.fecha, 1, 7) IN (SELECT value FROM json_each(?3)))
               AND {media_sql} AND {NOT_SKIPPED}"
        );
        let (n, bytes): (i64, i64) = self.con.query_row(&sql, params![now, month, periods_json], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok((n.max(0) as usize, bytes.max(0) as u64))
    }

    /// Streams up to `limit` pending parts after `after` (keyset pagination) in deterministic order.
    pub fn pending_parts_batch(
        &self,
        now: i64,
        month: Option<&str>,
        periods: Option<&BTreeSet<(i32, u8)>>,
        media: crate::config::MediaFilter,
        after: Option<&PendingCursor>,
        limit: usize,
    ) -> Result<Vec<(PendingCursor, PartJob)>> {
        let periods_json = periods_to_json(periods);
        let media_sql = media_filter_sql(media);
        let cursor_sql = if after.is_some() {
            format!("AND (a.fecha_unix, p.asset_id, {TIPO_RANK_SQL}) > (?4, ?5, ?6)")
        } else {
            String::new()
        };
        let sql = format!(
            "SELECT {JOB_COLUMNS}, a.fecha_unix, {TIPO_RANK_SQL}
             FROM partes p JOIN assets a ON a.id = p.asset_id
             WHERE p.estado <> 'verificado' AND p.proximo_intento <= ?1 AND a.borrado_icloud IS NULL
               AND {IN_LAST_LIST} AND (?2 IS NULL OR a.mes = ?2)
               AND (?3 IS NULL OR substr(a.fecha, 1, 7) IN (SELECT value FROM json_each(?3)))
               AND {media_sql} AND {NOT_SKIPPED}
               {cursor_sql}
             ORDER BY a.fecha_unix, p.asset_id, {TIPO_RANK_SQL}
             LIMIT ?7"
        );
        let mut st = self.con.prepare(&sql)?;
        let (c_ts, c_id, c_rk) = match after {
            Some(c) => (c.fecha_unix, c.asset_id.as_str(), c.tipo_rank),
            None => (0i64, "", 0i64),
        };
        let rows = st.query_map(params![now, month, periods_json, c_ts, c_id, c_rk, limit as i64], |r| {
            let job = job_from_row(r)?;
            let cursor = PendingCursor {
                fecha_unix: r.get(11)?,
                asset_id: job.asset_id.clone(),
                tipo_rank: r.get(12)?,
            };
            Ok((cursor, job))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn pending_parts_filtered(
        &self,
        now: i64,
        month: Option<&str>,
        periods: Option<&BTreeSet<(i32, u8)>>,
        media: crate::config::MediaFilter,
    ) -> Result<Vec<PartJob>> {
        self.pending_where(now, month, periods, media_filter_sql(media), NOT_SKIPPED)
    }

    fn pending_where(&self, now: i64, month: Option<&str>, periods: Option<&BTreeSet<(i32, u8)>>, media_sql: &str, hidden_sql: &str) -> Result<Vec<PartJob>> {
        let periods_json = periods_to_json(periods);
        let sql = format!(
            "SELECT {JOB_COLUMNS}
             FROM partes p JOIN assets a ON a.id = p.asset_id
             WHERE p.estado <> 'verificado' AND p.proximo_intento <= ?1 AND a.borrado_icloud IS NULL
               AND {IN_LAST_LIST} AND (?2 IS NULL OR a.mes = ?2)
               AND (?3 IS NULL OR substr(a.fecha, 1, 7) IN (SELECT value FROM json_each(?3)))
               AND {media_sql} AND {hidden_sql}
             ORDER BY a.fecha_unix, p.asset_id, {TIPO_RANK_SQL}"
        );
        let mut st = self.con.prepare(&sql)?;
        let rows = st.query_map(params![now, month, periods_json], job_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Unverified parts of an asset, as currently stored in the registry.
    pub fn jobs_for(&self, asset_id: &str) -> Result<Vec<PartJob>> {
        let sql = format!(
            "SELECT {JOB_COLUMNS} FROM partes p JOIN assets a ON a.id = p.asset_id
             WHERE p.asset_id = ?1 AND p.estado <> 'verificado'"
        );
        let mut st = self.con.prepare(&sql)?;
        let rows = st.query_map(params![asset_id], job_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Refreshed links without re-listing: updates existing parts of an already-registered asset
    /// (url, size, checksum, extension; forgives expired-link failures). Does not touch the list
    /// mark (`visto_en_lista`) or create new assets/parts: that belongs to full listing.
    pub fn update_links(&mut self, a: &IcloudAsset) -> Result<()> {
        let tx = self.con.transaction()?;
        for p in &a.parts {
            let exists = tx
                .query_row("SELECT 1 FROM partes WHERE asset_id = ?1 AND tipo = ?2", params![a.id, p.kind.as_str()], |_| Ok(()))
                .optional()?
                .is_some();
            if exists {
                tx.execute(UPSERT_PART, params![a.id, p.kind.as_str(), p.extension, p.size as i64, p.checksum, p.url])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn next_retry(&self, month: Option<&str>) -> Result<Option<i64>> {
        self.next_retry_in(month, None)
    }

    pub fn next_retry_in(&self, month: Option<&str>, periods: Option<&BTreeSet<(i32, u8)>>) -> Result<Option<i64>> {
        let periods_json = periods.map(|set| {
            let ym: Vec<String> = set.iter().map(|(y, m)| format!("{y:04}-{m:02}")).collect();
            serde_json::to_string(&ym).expect("periods as JSON")
        });
        let sql = format!(
            "SELECT MIN(p.proximo_intento) FROM partes p JOIN assets a ON a.id = p.asset_id
             WHERE p.estado <> 'verificado' AND a.borrado_icloud IS NULL AND {IN_LAST_LIST} AND {NOT_SKIPPED}
               AND (?1 IS NULL OR a.mes = ?1)
               AND (?2 IS NULL OR substr(a.fecha, 1, 7) IN (SELECT value FROM json_each(?2)))"
        );
        Ok(self.con.query_row(&sql, params![month, periods_json], |r| r.get::<_, Option<i64>>(0))?)
    }

    pub fn retry_now(&mut self) -> Result<()> {
        self.con.execute("UPDATE partes SET proximo_intento = 0 WHERE estado <> 'verificado'", [])?;
        Ok(())
    }

    pub fn path_taken(&self, key: &str) -> Result<bool> {
        Ok(self
            .con
            .query_row("SELECT 1 FROM partes WHERE ruta_clave = ?1", params![key], |_| Ok(()))
            .optional()?
            .is_some())
    }

    pub fn assign_path(&mut self, asset_id: &str, kind: PartKind, path: &str) -> Result<()> {
        self.con.execute(
            "UPDATE partes SET ruta = ?3, ruta_clave = ?4 WHERE asset_id = ?1 AND tipo = ?2",
            params![asset_id, kind.as_str(), path, path.to_lowercase()],
        )?;
        Ok(())
    }

    pub fn mark_verified(&mut self, asset_id: &str, kind: PartKind, sha256: &str) -> Result<()> {
        self.mark_verified_with(asset_id, kind, sha256, false)
    }

    /// `atypical`: non-standard structure in iCloud, confirmed by double download.
    pub fn mark_verified_with(&mut self, asset_id: &str, kind: PartKind, sha256: &str, atypical: bool) -> Result<()> {
        self.con.execute(
            "UPDATE partes SET estado = 'verificado', sha256 = ?3, intentos = 0, proximo_intento = 0, ultimo_error = NULL,
               sha_pendiente = NULL, estructura_atipica = ?4, sin_prueba = 0
             WHERE asset_id = ?1 AND tipo = ?2",
            params![asset_id, kind.as_str(), sha256, atypical],
        )?;
        Ok(())
    }

    /// Recorded before renaming verified `.part` to final filename (`atypical`: confirmed by double download).
    pub fn record_pending_sha(&mut self, asset_id: &str, kind: PartKind, sha256: &str, atypical: bool) -> Result<()> {
        self.con.execute(
            "UPDATE partes SET sha_pendiente = ?3, estructura_atipica = ?4 WHERE asset_id = ?1 AND tipo = ?2",
            params![asset_id, kind.as_str(), sha256, atypical],
        )?;
        Ok(())
    }

    pub fn record_failure(&mut self, asset_id: &str, kind: PartKind, error: &str, now: i64) -> Result<i64> {
        let attempts: i64 = self.con.query_row(
            "SELECT intentos FROM partes WHERE asset_id = ?1 AND tipo = ?2",
            params![asset_id, kind.as_str()],
            |r| r.get(0),
        )?;
        let attempts = attempts + 1;
        let (state, wait) = retry_backoff(attempts as u32);
        self.con.execute(
            "UPDATE partes SET intentos = ?3, proximo_intento = ?4, ultimo_error = ?5, estado = ?6 WHERE asset_id = ?1 AND tipo = ?2",
            params![asset_id, kind.as_str(), attempts, now + wait, error, state],
        )?;
        Ok(now + wait)
    }

    pub fn mark_for_redownload(&mut self, asset_id: &str, kind: PartKind, reason: &str) -> Result<()> {
        self.con.execute(
            "UPDATE partes SET estado = 'pendiente', sha256 = NULL, intentos = 0, proximo_intento = 0, ultimo_error = ?3,
               sha_pendiente = NULL, estructura_atipica = 0
             WHERE asset_id = ?1 AND tipo = ?2",
            params![asset_id, kind.as_str(), reason],
        )?;
        Ok(())
    }

    /// Path, size, and capture date of every verified file. Those only in the folder are left out: their
    /// date came from the file itself.
    pub fn dated_files(&self) -> Result<Vec<(String, u64, String)>> {
        let mut st = self.con.prepare(
            "SELECT p.ruta, p.tamano, a.fecha FROM partes p JOIN assets a ON a.id = p.asset_id
             WHERE p.estado = 'verificado' AND p.ruta IS NOT NULL AND a.biblioteca <> ?1 ORDER BY p.ruta",
        )?;
        let rows = st.query_map(params![crate::recover::LOCAL_LIBRARY], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn verified_parts(&self) -> Result<Vec<SavedPart>> {
        self.verified_parts_in(None)
    }

    pub fn verified_parts_in(&self, periods: Option<&BTreeSet<(i32, u8)>>) -> Result<Vec<SavedPart>> {
        let mut st = self.con.prepare(
            "SELECT asset_id, tipo, ruta, tamano, extension, sha256, estructura_atipica FROM partes
             WHERE estado = 'verificado' AND ruta IS NOT NULL AND sha256 IS NOT NULL
             AND (?1 IS NULL OR asset_id IN (SELECT id FROM assets WHERE substr(fecha, 1, 7) IN (SELECT value FROM json_each(?1)))) ORDER BY ruta",
        )?;
        let rows = st.query_map(params![periods_to_json(periods)], |r| {
            Ok(SavedPart {
                asset_id: r.get(0)?,
                kind: kind_from(r.get(1)?),
                path: r.get(2)?,
                size: r.get::<_, i64>(3)? as u64,
                extension: r.get(4)?,
                sha256: r.get(5)?,
                atypical_structure: r.get::<_, i64>(6)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Personal assets, from listing `mark`, captured and added before `cutoff_unix`, with all parts verified.
    /// Only those marked releasable. Separately counts unverified items and those with uncopied data.
    pub fn release_candidates(&self, mark: i64, cutoff_unix: i64) -> Result<ReleaseCandidates> {
        self.release_candidates_in(mark, cutoff_unix, None)
    }

    /// Like `release_candidates`, restricted to these capture years (if provided).
    pub fn release_candidates_in(&self, mark: i64, cutoff_unix: i64, years: Option<&BTreeSet<i32>>) -> Result<ReleaseCandidates> {
        let years_json = years.map(|a| serde_json::to_string(a).expect("years as JSON"));
        self.release_candidates_filtered(mark, cutoff_unix, IN_YEARS, years_json, Eligible::default())
    }

    /// Like `release_candidates`, applying any `Criteria` (days, target size, media filter, years, or months).
    pub fn release_candidates_for(&self, mark: i64, criteria: &crate::criteria::Criteria, now: i64) -> Result<ReleaseCandidates> {
        self.release_candidates_with(mark, criteria, now, Eligible::default())
    }

    pub fn release_candidates_with(&self, mark: i64, criteria: &crate::criteria::Criteria, now: i64, only: Eligible) -> Result<ReleaseCandidates> {
        use crate::criteria::{Criteria as C, ReleaseMedia as M};
        let cutoff = criteria.cutoff(now);
        let media_pred = |m: M| match m {
            M::All => "1=1",
            M::Videos => VIDEO_PRED_SQL,
            M::Photos => PHOTO_PRED_SQL,
        };
        match criteria {
            C::KeepDays(_) => self.release_candidates_filtered(mark, cutoff, IN_YEARS, None, only),
            C::VideosOnly(_) => self.release_candidates_filtered(mark, cutoff, VIDEOS_ONLY_SQL, None, only),
            C::PhotosOnly(_) => self.release_candidates_filtered(mark, cutoff, PHOTOS_ONLY_SQL, None, only),
            C::TargetBytes { bytes, largest_first, media } => {
                let sql = match media {
                    M::All => ALL_ELIGIBLE_SQL,
                    M::Videos => VIDEOS_ONLY_SQL,
                    M::Photos => PHOTOS_ONLY_SQL,
                };
                let mut rc = self.release_candidates_filtered(mark, cutoff, sql, None, only)?;
                if *bytes == 0 {
                    rc.candidates.clear();
                    return Ok(rc);
                }
                let cand_bytes = |c: &Candidate| -> u64 { c.parts.iter().map(|p| p.size).sum() };
                if *largest_first {
                    rc.candidates.sort_by_key(|c| std::cmp::Reverse(cand_bytes(c)));
                }
                let mut acc = 0u64;
                let mut take = 0usize;
                for c in &rc.candidates {
                    if acc >= *bytes {
                        break;
                    }
                    acc += cand_bytes(c);
                    take += 1;
                }
                rc.candidates.truncate(take);
                Ok(rc)
            }
            C::Years(y) => {
                let json = Some(serde_json::to_string(y).expect("years as JSON"));
                self.release_candidates_filtered(mark, cutoff, IN_YEARS, json, only)
            }
            C::Months(m) => {
                let ym: Vec<String> = m.iter().map(|(y, mo)| format!("{y:04}-{mo:02}")).collect();
                let json = Some(serde_json::to_string(&ym).expect("months as JSON"));
                self.release_candidates_filtered(mark, cutoff, IN_MONTHS, json, only)
            }
            C::ExcludeMonths(m) => {
                let ym: Vec<String> = m.iter().map(|(y, mo)| format!("{y:04}-{mo:02}")).collect();
                let json = Some(serde_json::to_string(&ym).expect("months as JSON"));
                self.release_candidates_filtered(mark, cutoff, NOT_IN_MONTHS, json, only)
            }
            C::PeriodMedia { months, keep, media } => {
                let ym: Vec<String> = months.iter().map(|(y, mo)| format!("{y:04}-{mo:02}")).collect();
                let json = Some(serde_json::to_string(&ym).expect("months as JSON"));
                let base_sql = if *keep { NOT_IN_MONTHS } else { IN_MONTHS };
                let sql = format!("({base_sql} AND {})", media_pred(*media));
                self.release_candidates_filtered(mark, cutoff, &sql, json, only)
            }
        }
    }

    fn release_candidates_filtered(&self, mark: i64, cutoff_unix: i64, filter_sql: &str, filter_param: Option<String>, only: Eligible) -> Result<ReleaseCandidates> {
        let Eligible { second_copy, keep_hidden } = only;
        let kept_hidden: i64 = if keep_hidden {
            self.con.query_row(
                &format!(
                    "SELECT COUNT(*) FROM assets a
                     WHERE a.biblioteca = ?3 AND a.borrado_icloud IS NULL AND a.visto_en_lista = ?1 AND MAX(a.fecha_unix, COALESCE(a.agregado_unix, a.fecha_unix)) < ?2
                       AND a.oculto = 1 AND {filter_sql}"
                ),
                params![mark, cutoff_unix, PERSONAL_LIBRARY, filter_param],
                |r| r.get(0),
            )?
        } else {
            0
        };
        let filter_sql = &format!("{filter_sql} AND {}", if keep_hidden { "a.oculto = 0" } else { "1 = 1" });
        let second_sql = if second_copy { IN_SECOND_COPY } else { "1 = 1" };
        let mut st = self.con.prepare(&format!(
            "SELECT a.id, a.nombre_base, a.fecha FROM assets a
             WHERE a.biblioteca = ?3 AND a.borrado_icloud IS NULL AND a.visto_en_lista = ?1 AND MAX(a.fecha_unix, COALESCE(a.agregado_unix, a.fecha_unix)) < ?2
               AND a.liberable = 1 AND {filter_sql}
               AND EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id)
               AND NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id
                              AND (p.estado <> 'verificado' OR p.sha256 IS NULL OR p.ruta IS NULL OR p.sin_prueba = 1))
               AND {second_sql}
             ORDER BY a.fecha_unix",
        ))?;
        let base: Vec<(String, String, String)> = st
            .query_map(params![mark, cutoff_unix, PERSONAL_LIBRARY, filter_param], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut st_p = self.con.prepare(
            "SELECT asset_id, tipo, ruta, tamano, extension, sha256, estructura_atipica FROM partes WHERE asset_id = ?1 ORDER BY tipo",
        )?;
        let mut candidates = Vec::with_capacity(base.len());
        for (id, base_name, date) in base {
            let parts = st_p
                .query_map(params![id], |r| {
                    Ok(SavedPart {
                        asset_id: r.get(0)?,
                        kind: kind_from(r.get(1)?),
                        path: r.get(2)?,
                        size: r.get::<_, i64>(3)? as u64,
                        extension: r.get(4)?,
                        sha256: r.get(5)?,
                        atypical_structure: r.get::<_, i64>(6)? != 0,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            candidates.push(Candidate { asset_id: id, base_name, date, parts });
        }
        let not_ready: i64 = self.con.query_row(
            &format!(
                "SELECT COUNT(*) FROM assets a
                 WHERE a.biblioteca = ?3 AND a.borrado_icloud IS NULL AND a.visto_en_lista = ?1 AND MAX(a.fecha_unix, COALESCE(a.agregado_unix, a.fecha_unix)) < ?2
                   AND a.liberable = 1 AND {filter_sql}
                   AND (NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id)
                        OR EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND (p.estado <> 'verificado' OR p.sin_prueba = 1)))"
            ),
            params![mark, cutoff_unix, PERSONAL_LIBRARY, filter_param],
            |r| r.get(0),
        )?;
        let non_releasable: i64 = self.con.query_row(
            &format!(
                "SELECT COUNT(*) FROM assets a
                 WHERE a.biblioteca = ?3 AND a.borrado_icloud IS NULL AND a.visto_en_lista = ?1 AND MAX(a.fecha_unix, COALESCE(a.agregado_unix, a.fecha_unix)) < ?2
                   AND a.liberable = 0 AND {filter_sql}"
            ),
            params![mark, cutoff_unix, PERSONAL_LIBRARY, filter_param],
            |r| r.get(0),
        )?;
        let no_second_copy: i64 = if second_copy {
            self.con.query_row(
                &format!(
                    "SELECT COUNT(*) FROM assets a
                     WHERE a.biblioteca = ?3 AND a.borrado_icloud IS NULL AND a.visto_en_lista = ?1 AND MAX(a.fecha_unix, COALESCE(a.agregado_unix, a.fecha_unix)) < ?2
                       AND a.liberable = 1 AND {filter_sql}
                       AND EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id)
                       AND NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND (p.estado <> 'verificado' OR p.sin_prueba = 1))
                       AND NOT ({IN_SECOND_COPY})"
                ),
                params![mark, cutoff_unix, PERSONAL_LIBRARY, filter_param],
                |r| r.get(0),
            )?
        } else {
            0
        };
        Ok(ReleaseCandidates { candidates, unverified: not_ready as u64, non_releasable: non_releasable as u64, no_second_copy: no_second_copy as u64, kept_hidden: kept_hidden as u64 })
    }

    pub fn mark_deleted(&mut self, asset_id: &str, when: &str) -> Result<()> {
        self.mark_deleted_at(asset_id, when, None)
    }

    /// Deleted in iCloud during release `session` (so it can be restored).
    pub fn mark_deleted_at(&mut self, asset_id: &str, when: &str, session: Option<&str>) -> Result<()> {
        self.con.execute("UPDATE assets SET borrado_icloud = ?2, sesion_borrado = ?3 WHERE id = ?1", params![asset_id, when, session])?;
        Ok(())
    }

    /// Back in iCloud (restored from "Recently Deleted").
    pub fn mark_restored(&mut self, asset_id: &str) -> Result<()> {
        self.con.execute("UPDATE assets SET borrado_icloud = NULL, sesion_borrado = NULL WHERE id = ?1", params![asset_id])?;
        Ok(())
    }

    /// The last release session that still has deleted items (by timestamp of last deletion).
    pub fn last_delete_session(&self) -> Result<Option<String>> {
        Ok(self
            .con
            .query_row(
                "SELECT sesion_borrado FROM assets WHERE sesion_borrado IS NOT NULL AND borrado_icloud IS NOT NULL
                 ORDER BY borrado_icloud DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Ids deleted in iCloud during release `session` (and not restored).
    pub fn session_ids(&self, session: &str) -> Result<Vec<String>> {
        let mut st = self.con.prepare("SELECT id FROM assets WHERE sesion_borrado = ?1 AND borrado_icloud IS NOT NULL ORDER BY fecha_unix")?;
        let rows = st.query_map(params![session], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<String>>>()?)
    }

    /// Recent deletion sessions that still have deleted items in iCloud, newest first.
    pub fn delete_sessions(&self, limit: usize) -> Result<Vec<DeleteSession>> {
        let mut st = self.con.prepare(
            "SELECT a.sesion_borrado,
                    MAX(a.borrado_icloud) AS deleted_at,
                    COUNT(DISTINCT a.id) AS items,
                    COALESCE(SUM(p.tamano), 0) AS bytes
             FROM assets a
             LEFT JOIN partes p ON p.asset_id = a.id
             WHERE a.sesion_borrado IS NOT NULL AND a.borrado_icloud IS NOT NULL
             GROUP BY a.sesion_borrado
             ORDER BY deleted_at DESC
             LIMIT ?1",
        )?;
        let rows = st.query_map(params![limit as i64], |r| {
            Ok(DeleteSession {
                session: r.get(0)?,
                deleted_at: r.get(1)?,
                items: r.get::<_, i64>(2)? as u64,
                bytes: r.get::<_, i64>(3)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Everything from the last listing still in iCloud, for instant selection calculations.
    pub fn release_inventory(&self) -> Result<Vec<InventoryRow>> {
        self.release_inventory_with(false)
    }

    /// `second_copy`: items missing from the second copy count as not copied.
    pub fn release_inventory_with(&self, second_copy: bool) -> Result<Vec<InventoryRow>> {
        self.release_inventory_only(Eligible { second_copy, keep_hidden: false })
    }

    /// `release_inventory` under the user's rules.
    pub fn release_inventory_for(&self, cfg: &crate::config::Config) -> Result<Vec<InventoryRow>> {
        self.release_inventory_only(cfg.release_rules().eligible())
    }

    fn release_inventory_only(&self, Eligible { second_copy, keep_hidden }: Eligible) -> Result<Vec<InventoryRow>> {
        let hidden_sql = if keep_hidden { "a.oculto = 0" } else { "1 = 1" };
        let second_sql = if second_copy { IN_SECOND_COPY } else { "1 = 1" };
        let Some(mark) = self.list_mark()? else { return Ok(vec![]) };
        let mut st = self.con.prepare(&format!(
            "SELECT a.fecha, a.fecha_unix, a.agregado_unix, a.biblioteca = ?2, a.liberable,
                    EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id)
                      AND NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id
                                     AND (p.estado <> 'verificado' OR p.sha256 IS NULL OR p.ruta IS NULL OR p.sin_prueba = 1))
                      AND {second_sql},
                    COALESCE((SELECT SUM(tamano) FROM partes p WHERE p.asset_id = a.id), 0),
                    EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND p.estructura_atipica = 1),
                    EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND p.tipo = 'original'
                           AND lower(p.extension) IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv'))
             FROM assets a WHERE a.borrado_icloud IS NULL AND a.visto_en_lista = ?1 AND {hidden_sql}",
        ))?;
        let rows = st.query_map(params![mark, PERSONAL_LIBRARY], |r| {
            let date: String = r.get(0)?;
            Ok(InventoryRow {
                year: date.get(..4).and_then(|a| a.parse().ok()).unwrap_or(0),
                month: date.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(0),
                date_unix: r.get(1)?,
                added_unix: r.get(2)?,
                personal: r.get(3)?,
                releasable: r.get(4)?,
                complete: r.get(5)?,
                bytes: r.get::<_, i64>(6)? as u64,
                atypical: r.get(7)?,
                is_video: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Capture periods (`YYYY-MM`) present in the latest iCloud listing, newest to oldest.
    pub fn available_periods(&self) -> Result<Vec<PeriodAvailability>> {
        let Some(mark) = self.list_mark()? else { return Ok(vec![]) };
        let mut st = self.con.prepare(&format!(
            "SELECT substr(a.fecha, 1, 7) AS ym,
                    COUNT(*) AS total,
                    COALESCE(SUM(NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id) OR a.id IN {INCOMPLETE}), 0) AS pending
             FROM assets a
             WHERE a.borrado_icloud IS NULL AND a.visto_en_lista = ?1 AND length(a.fecha) >= 7
               AND ({NOT_SKIPPED} OR a.id NOT IN {INCOMPLETE})
             GROUP BY ym
             ORDER BY ym DESC",
        ))?;
        let rows = st.query_map(params![mark], |r| {
            let ym: String = r.get(0)?;
            let year = ym.get(..4).and_then(|s| s.parse().ok()).unwrap_or(0);
            let month = ym.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(0);
            Ok(PeriodAvailability {
                year,
                month,
                total: r.get::<_, i64>(1)? as u64,
                pending: r.get::<_, i64>(2)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().filter(|p| p.year > 0 && (1..=12).contains(&p.month)).collect())
    }

    /// Items with every file saved, and items deleted from iCloud.
    pub fn saved_and_deleted(&self) -> Result<(u64, u64)> {
        let sql = format!(
            "SELECT (SELECT COUNT(*) FROM assets a WHERE EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id) AND a.id NOT IN {INCOMPLETE}),
                    (SELECT COUNT(*) FROM assets WHERE borrado_icloud IS NOT NULL)"
        );
        Ok(self.con.query_row(&sql, [], |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)))?)
    }

    pub fn summary(&self) -> Result<Summary> {
        let (parts, verified, pending, with_error, total_bytes, verified_bytes): (i64, i64, i64, i64, i64, i64) =
            self.con.query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(estado = 'verificado'), 0),
                        COALESCE(SUM(estado = 'pendiente'), 0),
                        COALESCE(SUM(estado = 'error'), 0),
                        COALESCE(SUM(tamano), 0),
                        COALESCE(SUM(CASE WHEN estado = 'verificado' THEN tamano ELSE 0 END), 0)
                 FROM partes",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )?;
        let assets: i64 = self.con.query_row("SELECT COUNT(*) FROM assets", [], |r| r.get(0))?;
        let (complete, deleted) = self.saved_and_deleted()?;
        let atypical: i64 =
            self.con.query_row("SELECT COUNT(*) FROM partes WHERE estado = 'verificado' AND estructura_atipica = 1", [], |r| r.get(0))?;
        Ok(Summary {
            assets: assets as u64,
            complete_assets: complete,
            parts: parts as u64,
            verified: verified as u64,
            pending: pending as u64,
            with_error: with_error as u64,
            total_bytes: total_bytes as u64,
            verified_bytes: verified_bytes as u64,
            deleted_icloud: deleted,
            atypical_structure: atypical as u64,
        })
    }

    /// How many items the last complete iCloud listing had (None if never listed).
    /// Used as expected total while re-listing.
    pub fn last_listing_assets(&self) -> Result<Option<u64>> {
        let Some(mark) = self.list_mark()? else { return Ok(None) };
        let n: i64 = self.con.query_row("SELECT COUNT(*) FROM assets WHERE visto_en_lista = ?1", params![mark], |r| r.get(0))?;
        Ok(Some(n as u64))
    }

    pub fn progress(&self) -> Result<Progress> {
        let cached: rusqlite::Result<(i64, i64, i64, i64, i64)> = self.con.query_row(
            "SELECT parts, verified, with_error, total_bytes, verified_bytes FROM progreso_cache WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        );
        let (parts, verified, with_error, total_bytes, verified_bytes) = match cached {
            Ok(row) => row,
            // Fallback for read-only connections opened on an older unmigrated database.
            Err(_) => self.con.query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(estado = 'verificado'), 0),
                        COALESCE(SUM(estado = 'error'), 0),
                        COALESCE(SUM(tamano), 0),
                        COALESCE(SUM(CASE WHEN estado = 'verificado' THEN tamano ELSE 0 END), 0)
                 FROM partes",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?,
        };
        // Hidden photos left out by choice are not missing.
        let (n, errors, bytes) = if self.read_meta(SKIP_HIDDEN_KEY)?.is_some() {
            self.con.query_row(
                "SELECT COUNT(*), COALESCE(SUM(p.estado = 'error'), 0), COALESCE(SUM(p.tamano), 0)
                 FROM assets a CROSS JOIN partes p ON p.asset_id = a.id WHERE a.oculto = 1 AND p.estado <> 'verificado'",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
            )?
        } else {
            (0, 0, 0)
        };
        let (parts, with_error, total_bytes) = (parts - n, with_error - errors, total_bytes - bytes);
        Ok(Progress {
            parts: parts as u64,
            verified: verified as u64,
            with_error: with_error as u64,
            total_bytes: total_bytes as u64,
            verified_bytes: verified_bytes as u64,
            last_listing: self.list_mark()?,
        })
    }

    /// Recent errors, one per line: "IMG_0001 (live): reason".
    pub fn errors(&self, limit: usize) -> Result<Vec<String>> {
        let mut st = self.con.prepare(
            "SELECT a.nombre_base, p.tipo, p.ultimo_error FROM partes p JOIN assets a ON a.id = p.asset_id
             WHERE p.estado <> 'verificado' AND p.ultimo_error IS NOT NULL ORDER BY p.intentos DESC LIMIT ?1",
        )?;
        let rows = st.query_map(params![limit as i64], |r| {
            Ok(format!("{} ({}): {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

/// One file as registered, with everything needed to rebuild the registry (see `catalog`).
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogPart {
    pub saved: SavedPart,
    pub checksum: String,
    pub unproven: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CatalogAsset {
    pub id: String,
    pub library: String,
    pub base_name: String,
    pub date: String,
    pub added_unix: Option<i64>,
    pub releasable: bool,
    pub favorite: bool,
    pub hidden: bool,
    pub deleted: Option<String>,
    pub delete_session: Option<String>,
    pub parts: Vec<CatalogPart>,
}

/// Verified file for the gallery.
#[derive(Debug, Clone, PartialEq)]
pub struct GalleryItem {
    pub asset_id: String,
    pub name: String,
    pub date: String,
    /// Registry relative path of the file to show (the edited version if there is one).
    pub path: String,
    pub video: bool,
    pub favorite: bool,
    /// No longer in iCloud.
    pub local_only: bool,
    /// In the Hidden album of the iPhone.
    pub hidden: bool,
}

/// Which photos the gallery shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GalleryQuery {
    /// Prefix of the capture date: `2024`, `2024-07` or `2024-07-15`.
    pub date: Option<String>,
    /// Part of the file name or of an album name.
    pub text: Option<String>,
    pub favorites: bool,
    pub videos: bool,
    /// Only the Hidden album. Without it, hidden photos are left out (except when asking for `ids`).
    pub hidden: bool,
    /// Only these ids (review before freeing up space).
    pub ids: Option<Vec<String>>,
}

/// How much is in the second copy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SecondCopyStats {
    pub files: u64,
    pub total: u64,
}

const VERIFIED_PART: &str = "p.estado = 'verificado' AND p.ruta IS NOT NULL AND p.sha256 IS NOT NULL";
const SECOND_COPY_JOIN: &str = "LEFT JOIN segunda_copia s ON s.asset_id = p.asset_id AND s.sha256 = p.sha256
     AND s.tipo = CASE p.tipo WHEN 'alternativa' THEN 'alternative' WHEN 'editada' THEN 'edited' ELSE p.tipo END";

impl Registry {
    /// No listing and no items: just created.
    pub fn is_blank(&self) -> Result<bool> {
        let any: bool = self.con.query_row("SELECT EXISTS(SELECT 1 FROM assets)", [], |r| r.get(0))?;
        Ok(!any && self.list_mark()?.is_none())
    }

    /// Reads the whole file looking for corruption.
    pub fn check_integrity(&self) -> Result<()> {
        let r: String = self.con.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        anyhow::ensure!(r == "ok", "damaged registry: {r}");
        Ok(())
    }

    /// Consistent copy of the registry at `path` (replaced only once complete).
    pub fn copy_to(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        let tmp = path.with_extension("tmp");
        let _ = std::fs::remove_file(&tmp);
        self.con.execute("VACUUM INTO ?1", params![tmp.to_string_lossy()])?;
        std::fs::File::options().write(true).open(&tmp)?.sync_all()?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    // --- Second copy ---

    /// Verified files, and whether the second copy has them recorded with the same content.
    pub fn second_copy_state(&self) -> Result<Vec<(SavedPart, bool)>> {
        let mut st = self.con.prepare(&format!(
            "SELECT p.asset_id, p.tipo, p.ruta, p.tamano, p.extension, p.sha256, p.estructura_atipica, s.sha256 IS NOT NULL
             FROM partes p {SECOND_COPY_JOIN} WHERE {VERIFIED_PART} ORDER BY p.ruta"
        ))?;
        let rows = st.query_map([], |r| Ok((saved_from_row(r)?, r.get(7)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Not verified here, not in iCloud any more, but recorded in the second copy.
    pub fn lost_in_second_copy(&self) -> Result<Vec<SavedPart>> {
        let join = SECOND_COPY_JOIN.replace("LEFT JOIN", "JOIN").replace("AND s.sha256 = p.sha256", "");
        let mut st = self.con.prepare(&format!(
            "SELECT p.asset_id, p.tipo, p.ruta, p.tamano, p.extension, s.sha256, 1
             FROM partes p {join} WHERE p.estado <> 'verificado' AND p.ruta IS NOT NULL AND p.asset_id NOT IN ({STILL_IN_ICLOUD})"
        ))?;
        let rows = st.query_map([], saved_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn second_copy_stats(&self) -> Result<SecondCopyStats> {
        Ok(self.con.query_row(
            &format!("SELECT COUNT(s.sha256), COUNT(*) FROM partes p {SECOND_COPY_JOIN} WHERE {VERIFIED_PART}"),
            [],
            |r| Ok(SecondCopyStats { files: r.get::<_, i64>(0)? as u64, total: r.get::<_, i64>(1)? as u64 }),
        )?)
    }

    pub fn record_second_copy(&mut self, asset_id: &str, kind: PartKind, sha256: &str) -> Result<()> {
        self.con.execute("INSERT OR REPLACE INTO segunda_copia(asset_id, tipo, sha256) VALUES(?1, ?2, ?3)", params![asset_id, kind.as_str(), sha256])?;
        Ok(())
    }

    pub fn forget_second_copy(&mut self, asset_id: &str, kind: PartKind) -> Result<()> {
        self.con.execute("DELETE FROM segunda_copia WHERE asset_id = ?1 AND tipo = ?2", params![asset_id, kind.as_str()])?;
        Ok(())
    }

    /// The second copy lives in `folder`: what was recorded for another folder does not count.
    pub fn set_second_copy_folder(&mut self, folder: &str) -> Result<()> {
        if self.read_meta("segunda_copia_carpeta")?.as_deref() != Some(folder) {
            self.con.execute("DELETE FROM segunda_copia", [])?;
            self.save_meta("segunda_copia_carpeta", folder)?;
        }
        Ok(())
    }

    // --- Albums ---

    /// Current contents of an album. Items already freed from iCloud keep the album they were in.
    pub fn save_album(&mut self, a: &IcloudAlbum) -> Result<()> {
        let tx = self.con.transaction()?;
        tx.execute(
            "INSERT INTO albumes(id, nombre, biblioteca) VALUES(?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET nombre = excluded.nombre, biblioteca = excluded.biblioteca",
            params![a.id, a.name, a.library],
        )?;
        tx.execute(&format!("DELETE FROM album_assets WHERE album_id = ?1 AND asset_id IN ({STILL_IN_ICLOUD})"), params![a.id])?;
        {
            let mut st = tx.prepare("INSERT OR IGNORE INTO album_assets(album_id, asset_id) VALUES(?1, ?2)")?;
            for id in &a.items {
                st.execute(params![a.id, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// After reading all albums: those not in `seen` were deleted in iCloud (kept only for freed items).
    pub fn drop_albums_except(&mut self, seen: &BTreeSet<String>) -> Result<()> {
        let seen = serde_json::to_string(seen)?;
        let tx = self.con.transaction()?;
        tx.execute(
            &format!("DELETE FROM album_assets WHERE album_id NOT IN (SELECT value FROM json_each(?1)) AND asset_id IN ({STILL_IN_ICLOUD})"),
            params![seen],
        )?;
        tx.execute(
            "DELETE FROM albumes WHERE id NOT IN (SELECT value FROM json_each(?1)) AND id NOT IN (SELECT album_id FROM album_assets)",
            params![seen],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn albums(&self) -> Result<Vec<IcloudAlbum>> {
        let mut st = self.con.prepare("SELECT id, nombre, biblioteca FROM albumes ORDER BY nombre, id")?;
        let mut albums = st
            .query_map([], |r| Ok(IcloudAlbum { id: r.get(0)?, name: r.get(1)?, library: r.get(2)?, items: vec![] }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut st = self.con.prepare("SELECT asset_id FROM album_assets WHERE album_id = ?1 ORDER BY asset_id")?;
        for a in &mut albums {
            a.items = st.query_map(params![a.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        }
        Ok(albums)
    }

    // --- Catalog and recovery ---

    /// Every item with at least one verified file.
    pub fn catalog_assets(&self) -> Result<Vec<CatalogAsset>> {
        let mut parts: std::collections::HashMap<String, Vec<CatalogPart>> = Default::default();
        let mut st = self.con.prepare(&format!(
            "SELECT p.asset_id, p.tipo, p.ruta, p.tamano, p.extension, p.sha256, p.estructura_atipica, p.checksum_apple, p.sin_prueba
             FROM partes p WHERE {VERIFIED_PART} ORDER BY p.asset_id, {TIPO_RANK_SQL}"
        ))?;
        for p in st.query_map([], |r| Ok(CatalogPart { saved: saved_from_row(r)?, checksum: r.get(7)?, unproven: r.get(8)? }))? {
            let p = p?;
            parts.entry(p.saved.asset_id.clone()).or_default().push(p);
        }
        let mut st = self.con.prepare(
            "SELECT id, biblioteca, nombre_base, fecha, agregado_unix, liberable, favorito, oculto, borrado_icloud, sesion_borrado
             FROM assets ORDER BY fecha_unix, id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(CatalogAsset {
                id: r.get(0)?,
                library: r.get(1)?,
                base_name: r.get(2)?,
                date: r.get(3)?,
                added_unix: r.get(4)?,
                releasable: r.get(5)?,
                favorite: r.get(6)?,
                hidden: r.get(7)?,
                deleted: r.get(8)?,
                delete_session: r.get(9)?,
                parts: vec![],
            })
        })?;
        let mut out = Vec::new();
        for a in rows {
            let mut a = a?;
            if let Some(p) = parts.remove(&a.id) {
                a.parts = p;
                out.push(a);
            }
        }
        Ok(out)
    }

    /// Registers an item already on disk (from a catalog or found in the folder) that is not registered yet.
    pub fn import_asset(&mut self, a: &CatalogAsset) -> Result<()> {
        let f = layout::parse_date(&a.date).with_context(|| format!("invalid date in {}", a.id))?;
        let tx = self.con.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO assets(id, biblioteca, nombre_base, fecha, fecha_unix, mes, visto_en_lista, liberable, agregado_unix, favorito, oculto, borrado_icloud, sesion_borrado)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                a.id, a.library, a.base_name, a.date, f.timestamp(), layout::month_key(&f), a.releasable, a.added_unix,
                a.favorite, a.hidden, a.deleted, a.delete_session
            ],
        )?;
        for p in &a.parts {
            let s = &p.saved;
            tx.execute(
                "INSERT OR IGNORE INTO partes(asset_id, tipo, extension, tamano, checksum_apple, url, ruta, ruta_clave, estado, sha256, estructura_atipica, sin_prueba)
                 VALUES(?1, ?2, ?3, ?4, ?5, '', ?6, ?7, 'verificado', ?8, ?9, ?10)",
                params![
                    a.id, s.kind.as_str(), s.extension, s.size as i64, p.checksum, s.path, s.path.to_lowercase(), s.sha256,
                    s.atypical_structure, p.unproven
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Paths in use, in lowercase.
    pub fn known_paths(&self) -> Result<std::collections::HashSet<String>> {
        let mut st = self.con.prepare("SELECT ruta_clave FROM partes WHERE ruta_clave IS NOT NULL")?;
        let rows = st.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A pending part was found on disk at `path`. `unproven`: nothing proves it equals iCloud's file.
    pub fn adopt_part(&mut self, asset_id: &str, kind: PartKind, path: &str, sha256: &str, unproven: bool) -> Result<()> {
        self.assign_path(asset_id, kind, path)?;
        self.mark_verified(asset_id, kind, sha256)?;
        self.con.execute(
            "UPDATE partes SET sin_prueba = ?3 WHERE asset_id = ?1 AND tipo = ?2",
            params![asset_id, kind.as_str(), unproven],
        )?;
        Ok(())
    }

    /// Files adopted without proof that are still in iCloud.
    pub fn unproven_count(&self) -> Result<u64> {
        let n: i64 = self.con.query_row(
            &format!("SELECT COUNT(*) FROM partes WHERE sin_prueba = 1 AND estado = 'verificado' AND asset_id IN ({STILL_IN_ICLOUD})"),
            [],
            |r| r.get(0),
        )?;
        Ok(n as u64)
    }

    /// Downloads them again on the next round, which replaces them with a proven copy.
    pub fn redownload_unproven(&mut self) -> Result<usize> {
        Ok(self.con.execute(
            &format!(
                "UPDATE partes SET estado = 'pendiente', sha256 = NULL, proximo_intento = 0, intentos = 0
                 WHERE sin_prueba = 1 AND estado = 'verificado' AND asset_id IN ({STILL_IN_ICLOUD})"
            ),
            [],
        )?)
    }

    /// In the last listing and not freed: it can be downloaded again.
    pub fn in_icloud(&self, asset_id: &str) -> Result<bool> {
        Ok(self.con.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM ({STILL_IN_ICLOUD}) WHERE id = ?1)"),
            params![asset_id],
            |r| r.get(0),
        )?)
    }

    // --- Gallery ---

    /// Months with verified photos, newest first: (`YYYY-MM`, items).
    pub fn gallery_months(&self) -> Result<Vec<(String, u64)>> {
        let mut st = self.con.prepare(&format!(
            "SELECT substr(a.fecha, 1, 7) AS m, COUNT(*) FROM assets a
             WHERE NOT a.oculto AND EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND {VERIFIED_PART})
             GROUP BY m ORDER BY m DESC"
        ))?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Is there any verified photo in the Hidden album?
    pub fn has_hidden(&self) -> Result<bool> {
        let sql = format!("SELECT EXISTS(SELECT 1 FROM assets a JOIN partes p ON p.asset_id = a.id WHERE a.oculto AND {VERIFIED_PART})");
        Ok(self.con.query_row(&sql, [], |r| r.get(0))?)
    }

    /// Verified photos matching `q`, newest first.
    pub fn gallery(&self, q: &GalleryQuery) -> Result<Vec<GalleryItem>> {
        let like = |s: &str| s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        let ids = q.ids.as_ref().map(serde_json::to_string).transpose()?;
        // The edited version is what the user sees in Photos; a Live Photo is shown as its photo.
        let mut st = self.con.prepare(&format!(
            "SELECT a.id, a.nombre_base, a.fecha, v.ruta, {VIDEO_PRED_SQL}, a.favorito,
                    a.borrado_icloud IS NOT NULL OR a.visto_en_lista <> COALESCE((SELECT CAST(valor AS INTEGER) FROM meta WHERE clave = 'marca_lista'), 0),
                    a.oculto
             FROM assets a JOIN partes v ON v.asset_id = a.id AND v.tipo = (
               SELECT p.tipo FROM partes p WHERE p.asset_id = a.id AND {VERIFIED_PART}
               ORDER BY CASE p.tipo WHEN 'edited' THEN 0 WHEN 'editada' THEN 0 WHEN 'original' THEN 1 WHEN 'live' THEN 3 ELSE 2 END LIMIT 1)
             WHERE (?1 IS NULL OR a.fecha LIKE ?1 || '%')
               AND (?2 IS NULL OR a.nombre_base LIKE '%' || ?2 || '%' ESCAPE '\\'
                    OR a.id IN (SELECT m.asset_id FROM album_assets m JOIN albumes b ON b.id = m.album_id
                                WHERE b.nombre LIKE '%' || ?2 || '%' ESCAPE '\\'))
               AND (NOT ?3 OR a.favorito) AND (NOT ?4 OR {VIDEO_PRED_SQL})
               AND (?5 IS NULL OR a.id IN (SELECT value FROM json_each(?5)))
               AND (a.oculto = ?6 OR (?5 IS NOT NULL AND NOT ?6))
             ORDER BY a.fecha_unix DESC, a.id"
        ))?;
        let rows = st.query_map(params![q.date, q.text.as_deref().map(like), q.favorites, q.videos, ids, q.hidden], |r| {
            Ok(GalleryItem {
                asset_id: r.get(0)?,
                name: r.get(1)?,
                date: r.get(2)?,
                path: r.get(3)?,
                video: r.get(4)?,
                favorite: r.get(5)?,
                local_only: r.get(6)?,
                hidden: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// Ids in the last listing that were not freed.
const STILL_IN_ICLOUD: &str = "SELECT id FROM assets WHERE borrado_icloud IS NULL
    AND visto_en_lista = CAST((SELECT valor FROM meta WHERE clave = 'marca_lista') AS INTEGER)";

fn saved_from_row(r: &rusqlite::Row) -> rusqlite::Result<SavedPart> {
    Ok(SavedPart {
        asset_id: r.get(0)?,
        kind: kind_from(r.get(1)?),
        path: r.get(2)?,
        size: r.get::<_, i64>(3)? as u64,
        extension: r.get(4)?,
        sha256: r.get(5)?,
        atypical_structure: r.get::<_, i64>(6)? != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{IcloudAsset, IcloudPart, PartKind};
    use PartKind::*;

    const AUG: &str = "2026-08-10T19:37:18-04:00";
    const OLD: &str = "2025-01-10T10:00:00-05:00";

    fn asset(id: &str, lib: &str, date: &str, parts: &[(PartKind, u64)]) -> IcloudAsset {
        IcloudAsset {
            id: id.into(),
            library: lib.into(),
            base_name: format!("IMG_{id}"),
            date: date.into(),
            added_date: None,
            releasable: true,
            favorite: false,
            hidden: false,
            parts: parts
                .iter()
                .map(|(t, n)| IcloudPart { kind: *t, size: *n, url: format!("http://x/{id}/{}", t.as_str()), extension: "HEIC".into(), checksum: "c".into() })
                .collect(),
        }
    }

    fn list_all(r: &mut Registry, assets: &[IcloudAsset], mark: i64) {
        for a in assets {
            r.upsert_asset(a, mark).unwrap();
        }
        r.save_list_mark(mark).unwrap();
    }

    #[test]
    fn hidden_photos_left_out_are_not_pending_but_saved_ones_count() {
        use crate::config::MediaFilter::All;
        let mut r = Registry::in_memory().unwrap();
        let d = "2020-05-10T12:00:00-03:00";
        let mut assets = vec![asset("A", "PrimarySync", d, &[(PartKind::Original, 10)]), asset("H", "PrimarySync", d, &[(PartKind::Original, 100)]), asset("S", "PrimarySync", d, &[(PartKind::Original, 1000)])];
        assets[1].hidden = true;
        assets[2].hidden = true;
        list_all(&mut r, &assets, 7);
        mark_copied(&mut r, "S", PartKind::Original);
        for _ in 0..20 {
            r.record_failure("H", PartKind::Original, "x", 1).unwrap();
        }
        let seen = |r: &Registry| {
            let ids: Vec<String> = r.pending_parts(1 << 40, None).unwrap().into_iter().map(|p| p.asset_id).collect();
            assert_eq!(r.pending_parts_stats(1 << 40, None, None, All).unwrap().0, ids.len());
            let p = r.progress().unwrap();
            let months = r.available_periods().unwrap();
            (ids, (p.verified, p.parts, p.with_error, p.total_bytes), (months[0].total, months[0].pending))
        };
        let before = seen(&r);
        assert_eq!(before, (vec!["A".to_string(), "H".into()], (1, 3, 1, 1110), (3, 2)));
        r.set_skip_hidden(true).unwrap();
        r.set_skip_hidden(true).unwrap();
        assert_eq!(seen(&r), (vec!["A".to_string()], (1, 2, 0, 1010), (2, 1)));
        assert_eq!(r.unverified_parts().unwrap().len(), 2, "recovery still recognizes their files");
        assert_eq!(r.saved_and_deleted().unwrap(), (1, 0));
        r.set_skip_hidden(false).unwrap();
        assert_eq!(seen(&r), before, "turning it on again brings them back");
    }

    fn mark_copied(r: &mut Registry, id: &str, kind: PartKind) {
        r.assign_path(id, kind, &format!(r"x\{id}.{}", kind.as_str())).unwrap();
        r.mark_verified(id, kind, "sha").unwrap();
    }

    #[test]
    fn upsert_creates_pending_parts() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10), (Live, 5)])], 100);
        let p = r.pending_parts(1000, None).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].kind, Original);
        assert_eq!(p[0].path, None);
        assert_eq!(p[0].size, 10);
    }

    #[test]
    fn relist_without_changes_keeps_verified() {
        let mut r = Registry::in_memory().unwrap();
        let a = asset("A1", "PrimarySync", AUG, &[(Original, 10)]);
        list_all(&mut r, std::slice::from_ref(&a), 100);
        mark_copied(&mut r, "A1", Original);
        list_all(&mut r, &[a], 200);
        assert!(r.pending_parts(1000, None).unwrap().is_empty());
        assert_eq!(r.verified_parts().unwrap()[0].sha256, "sha");
    }

    #[test]
    fn size_change_returns_to_pending() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Edited, 10)])], 100);
        mark_copied(&mut r, "A1", Edited);
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Edited, 11)])], 200);
        let p = r.pending_parts(1000, None).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].size, 11);
    }

    #[test]
    fn checksum_change_with_same_size_returns_to_pending() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Edited, 10)])], 100);
        mark_copied(&mut r, "A1", Edited);
        let mut other = asset("A1", "PrimarySync", AUG, &[(Edited, 10)]);
        other.parts[0].checksum = "other".into();
        list_all(&mut r, &[other], 200);
        let p = r.pending_parts(1000, None).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].checksum, "other");
        assert!(r.verified_parts().unwrap().is_empty());
    }

    #[test]
    fn items_no_longer_in_icloud_are_not_attempted() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
        list_all(&mut r, &[asset("A2", "PrimarySync", AUG, &[(Original, 10)])], 200);
        let p = r.pending_parts(1000, None).unwrap();
        assert_eq!(p.iter().map(|t| t.asset_id.as_str()).collect::<Vec<_>>(), vec!["A2"]);
    }

    #[test]
    fn failures_with_exponential_backoff_and_error_after_10() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
        r.record_failure("A1", Original, "cut", 1000).unwrap();
        assert!(r.pending_parts(1000, None).unwrap().is_empty());
        assert_eq!(r.pending_parts(1005, None).unwrap().len(), 1);
        assert_eq!(r.next_retry(None).unwrap(), Some(1005));
        for _ in 0..9 {
            r.record_failure("A1", Original, "cut", 1000).unwrap();
        }
        assert_eq!(r.summary().unwrap().with_error, 1);
        assert_eq!(retry_backoff(10), ("error", 6 * 3600));
        r.retry_now().unwrap();
        assert_eq!(r.pending_parts(1000, None).unwrap().len(), 1);
    }

    #[test]
    fn relist_forgives_expired_link_failures() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[
            asset("A1", "PrimarySync", AUG, &[(Original, 10)]),
            asset("A2", "PrimarySync", AUG, &[(Original, 10)]),
            asset("A3", "PrimarySync", AUG, &[(Original, 10)]),
        ], 100);
        for _ in 0..10 {
            r.record_failure("A1", Original, "download link expired (HTTP 410)", 1000).unwrap();
        }
        r.record_failure("A2", Original, "download link expired (HTTP 403)", 1000).unwrap();
        r.record_failure("A3", Original, "network error: cut", 1000).unwrap();
        assert_eq!(r.summary().unwrap().with_error, 1);
        list_all(&mut r, &[
            asset("A1", "PrimarySync", AUG, &[(Original, 10)]),
            asset("A2", "PrimarySync", AUG, &[(Original, 10)]),
            asset("A3", "PrimarySync", AUG, &[(Original, 10)]),
        ], 200);
        let ids: Vec<_> = r.pending_parts(1000, None).unwrap().into_iter().map(|t| t.asset_id).collect();
        assert_eq!(ids, vec!["A1", "A2"], "expired ones return immediately; real failure still waits");
        assert_eq!(r.summary().unwrap().with_error, 0);
        assert_eq!(r.errors(10).unwrap(), vec!["IMG_A3 (original): network error: cut"]);
        r.record_failure("A1", Original, "cut", 1000).unwrap();
        assert_eq!(r.pending_parts(1005, None).unwrap().len(), 3);
    }

    #[test]
    fn relist_forgives_legacy_jpeg_missing_eoi_false_failure() {
        let mut r = Registry::in_memory().unwrap();
        let a = || vec![asset("A1", "PrimarySync", AUG, &[(Original, 10)]), asset("A2", "PrimarySync", AUG, &[(Original, 10)])];
        list_all(&mut r, &a(), 100);
        for _ in 0..10 {
            r.record_failure("A1", Original, "verificación: archivo incompleto o dañado: JPEG sin marcador de fin", 1000).unwrap();
        }
        r.record_failure("A2", Original, "network error: cut", 1000).unwrap();
        assert!(r.pending_parts(1000, None).unwrap().is_empty());
        list_all(&mut r, &a(), 200);
        let ids: Vec<_> = r.pending_parts(1000, None).unwrap().into_iter().map(|t| t.asset_id).collect();
        assert_eq!(ids, vec!["A1"]);
        assert_eq!(r.summary().unwrap().with_error, 0);
    }

    #[test]
    fn relist_forgives_structure_failures_for_double_download() {
        let mut r = Registry::in_memory().unwrap();
        let ids = ["A1", "A2", "A3", "A4"];
        let a = || ids.iter().map(|i| asset(i, "PrimarySync", AUG, &[(Original, 10)])).collect::<Vec<_>>();
        list_all(&mut r, &a(), 100);
        for _ in 0..10 {
            r.record_failure("A1", Original, "verification: incomplete or damaged file: JPEG truncated before end marker", 1000).unwrap();
        }
        r.record_failure("A2", Original, "verification: incomplete or damaged file: PNG missing final IEND chunk", 1000).unwrap();
        r.record_failure("A3", Original, "verificación: archivo incompleto o dañado: JPEG sin marcador de fin", 1000).unwrap();
        r.record_failure("A4", Original, "the two downloads do not match", 1000).unwrap();
        list_all(&mut r, &a(), 200);
        let pend: Vec<_> = r.pending_parts(1000, None).unwrap().into_iter().map(|t| t.asset_id).collect();
        assert_eq!(pend, vec!["A1", "A2", "A3"], "mismatch failure keeps its backoff");
        assert_eq!(r.summary().unwrap().with_error, 0);
        assert_eq!(r.errors(10).unwrap(), vec!["IMG_A4 (original): the two downloads do not match"]);
    }

    #[test]
    fn atypical_flag_saved_and_cleared_on_content_change() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
        r.record_pending_sha("A1", Original, "abc", true).unwrap();
        assert!(r.pending_parts(1000, None).unwrap()[0].atypical_structure);
        r.assign_path("A1", Original, "x").unwrap();
        r.mark_verified_with("A1", Original, "abc", true).unwrap();
        assert!(r.verified_parts().unwrap()[0].atypical_structure);
        assert_eq!(r.summary().unwrap().atypical_structure, 1);
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 200);
        assert!(r.verified_parts().unwrap()[0].atypical_structure, "relisting without changes preserves it");
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 11)])], 300);
        assert!(!r.pending_parts(1000, None).unwrap()[0].atypical_structure);
        r.mark_verified("A1", Original, "def").unwrap();
        assert_eq!(r.summary().unwrap().atypical_structure, 0);
    }

    #[test]
    fn update_links_does_not_change_mark_or_create_anything() {
        let mut r = Registry::in_memory().unwrap();
        let a = asset("A1", "PrimarySync", "2026-08-10T19:37:18-04:00", &[(Original, 10)]);
        list_all(&mut r, std::slice::from_ref(&a), 1000);
        r.record_failure("A1", Original, "download link expired (HTTP 410)", 1000).unwrap();
        let mut updated = a.clone();
        updated.parts[0].url = "http://x/new?e=99".into();
        // A new part or unknown asset is not registered here (full listing only).
        updated.parts.push(IcloudPart { kind: Live, size: 5, url: "u".into(), extension: "MOV".into(), checksum: "c".into() });
        r.update_links(&updated).unwrap();
        let mut other = asset("B1", "PrimarySync", "2026-08-10T19:37:18-04:00", &[(Original, 10)]);
        other.parts[0].url = "http://x/b".into();
        r.update_links(&other).unwrap();
        assert_eq!(r.last_listing_assets().unwrap(), Some(1), "mark remains the listing one");
        let p = r.pending_parts(1000, None).unwrap();
        assert_eq!(p.len(), 1, "expired-link failure is forgiven and no new parts appear");
        assert_eq!(p[0].url, "http://x/new?e=99");
        assert_eq!(r.jobs_for("A1").unwrap(), p);
        assert!(r.jobs_for("B1").unwrap().is_empty());
        let seen: i64 = r.con.query_row("SELECT visto_en_lista FROM assets WHERE id = 'A1'", [], |f| f.get(0)).unwrap();
        assert_eq!(seen, 1000);
    }

    #[test]
    fn filter_by_month() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[
            asset("A1", "PrimarySync", AUG, &[(Original, 10)]),
            asset("A2", "PrimarySync", "2026-09-02T10:00:00-04:00", &[(Original, 10)]),
        ], 100);
        let p = r.pending_parts(1000, Some("2026-08")).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].asset_id, "A1");
    }

    #[test]
    fn path_taken_is_case_insensitive() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
        r.assign_path("A1", Original, r"2026\2026-08\IMG_A1.HEIC").unwrap();
        assert!(r.path_taken(r"2026\2026-08\img_a1.heic").unwrap());
        assert!(!r.path_taken(r"2026\2026-08\other.heic").unwrap());
    }

    #[test]
    fn release_candidates_applies_rules() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A5", "PrimarySync", OLD, &[(Original, 1)])], 100);
        mark_copied(&mut r, "A5", Original);
        list_all(&mut r, &[
            asset("A1", "PrimarySync", OLD, &[(Original, 1), (Live, 1)]),
            asset("A2", "SharedSync-1", OLD, &[(Original, 1)]),
            asset("A3", "PrimarySync", OLD, &[(Original, 1), (Live, 1)]),
            asset("A4", "PrimarySync", AUG, &[(Original, 1)]),
        ], 200);
        for (id, t) in [("A1", Original), ("A1", Live), ("A2", Original), ("A3", Original), ("A4", Original)] {
            mark_copied(&mut r, id, t);
        }
        let cutoff = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().timestamp();
        let c = r.release_candidates(200, cutoff).unwrap();
        assert_eq!(c.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["A1"]);
        assert_eq!(c.candidates[0].parts.len(), 2);
        assert_eq!(c.unverified, 1); // A3: missing Live
        assert_eq!(c.non_releasable, 0);
        r.mark_deleted("A1", "2026-11-07T10:00:00-05:00").unwrap();
        assert!(r.release_candidates(200, cutoff).unwrap().candidates.is_empty());
    }

    #[test]
    fn candidates_by_years_and_inventory_match_selection() {
        use crate::criteria::{select, Criteria};
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[
            asset("A1", "PrimarySync", "2023-05-01T10:00:00-04:00", &[(Original, 5)]),
            asset("A2", "PrimarySync", "2024-05-01T10:00:00-04:00", &[(Original, 7), (Live, 1)]),
            asset("A3", "PrimarySync", "2024-12-31T23:30:00-05:00", &[(Original, 2)]),
            asset("C1", "SharedSync-1", "2024-05-01T10:00:00-04:00", &[(Original, 1)]),
            asset("A4", "PrimarySync", "2024-06-01T10:00:00-04:00", &[(Original, 1)]),
        ], 100);
        for (id, t) in [("A1", Original), ("A2", Original), ("A2", Live), ("A3", Original), ("C1", Original)] {
            mark_copied(&mut r, id, t);
        }
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-07T00:00:00Z").unwrap().timestamp();
        let c = Criteria::Years([2024].into_iter().collect());
        let cand = r.release_candidates_in(100, c.cutoff(now), c.years()).unwrap();
        assert_eq!(cand.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["A2", "A3"], "local capture year");
        assert_eq!(cand.unverified, 1); // A4
        let inv = r.release_inventory().unwrap();
        assert_eq!(inv.len(), 5);
        let s = select(&inv, &c, now);
        assert_eq!((s.items, s.bytes, s.not_copied, s.shared), (2, 10, 1, 1));
        let all = Criteria::KeepDays(30);
        let cand = r.release_candidates_in(100, all.cutoff(now), all.years()).unwrap();
        assert_eq!(cand.candidates.len() as u64, select(&inv, &all, now).items);
        // Delete sessions: last one, its ids, and restore.
        r.mark_deleted_at("A1", "2026-11-01T10:00:00-05:00", Some("s1")).unwrap();
        r.mark_deleted_at("A2", "2026-11-02T10:00:00-05:00", Some("s2")).unwrap();
        r.mark_deleted_at("A3", "2026-11-02T10:00:01-05:00", Some("s2")).unwrap();
        assert_eq!(r.last_delete_session().unwrap().as_deref(), Some("s2"));
        assert_eq!(r.session_ids("s2").unwrap(), vec!["A2", "A3"]);
        r.mark_restored("A2").unwrap();
        assert_eq!(r.session_ids("s2").unwrap(), vec!["A3"]);
        assert_eq!(r.release_inventory().unwrap().len(), 3, "restored returns to inventory");
    }

    #[test]
    fn non_releasable_are_never_candidates() {
        let mut r = Registry::in_memory().unwrap();
        let mut a = asset("A1", "PrimarySync", OLD, &[(Original, 1)]);
        a.releasable = false;
        let b = asset("A2", "PrimarySync", OLD, &[(Original, 1), (Alternative, 1)]);
        list_all(&mut r, &[a, b], 100);
        for (id, t) in [("A1", Original), ("A2", Original), ("A2", Alternative)] {
            mark_copied(&mut r, id, t);
        }
        let cutoff = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().timestamp();
        let c = r.release_candidates(100, cutoff).unwrap();
        assert_eq!(c.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["A2"]);
        assert_eq!(c.candidates[0].parts.len(), 2);
        assert_eq!((c.unverified, c.non_releasable), (0, 1));
    }

    #[test]
    fn recently_added_is_kept_even_if_photo_is_old() {
        let mut r = Registry::in_memory().unwrap();
        let mut a = asset("A1", "PrimarySync", OLD, &[(Original, 1)]);
        a.added_date = Some("2026-10-01T10:00:00-04:00".into());
        let b = asset("A2", "PrimarySync", OLD, &[(Original, 1)]);
        let mut c = asset("A3", "PrimarySync", OLD, &[(Original, 1)]);
        c.added_date = Some("2024-01-01T10:00:00-05:00".into()); // before capture: capture wins
        list_all(&mut r, &[a, b, c], 100);
        for id in ["A1", "A2", "A3"] {
            mark_copied(&mut r, id, Original);
        }
        let cutoff = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().timestamp();
        let c = r.release_candidates(100, cutoff).unwrap();
        assert_eq!(c.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["A2", "A3"]);
    }

    #[test]
    fn pending_parts_order() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Edited, 1), (Alternative, 1), (Live, 1), (Original, 1)])], 100);
        let kinds: Vec<_> = r.pending_parts(1000, None).unwrap().iter().map(|t| t.kind).collect();
        assert_eq!(kinds, vec![Original, Live, Alternative, Edited]);
    }

    #[test]
    fn migrates_legacy_db_without_pending_sha() {
        let con = Connection::open_in_memory().unwrap();
        let old = SCHEMA.replace("  sha_pendiente TEXT,\n  estructura_atipica INTEGER NOT NULL DEFAULT 0,\n", "")
            .replace("borrado_icloud TEXT,\n  liberable INTEGER NOT NULL DEFAULT 1,\n  agregado_unix INTEGER", "borrado_icloud TEXT");
        con.execute_batch(&old).unwrap();
        assert!(con.prepare("SELECT sha_pendiente FROM partes").is_err());
        assert!(con.prepare("SELECT liberable FROM assets").is_err());
        assert!(con.prepare("SELECT agregado_unix FROM assets").is_err());
        assert!(con.prepare("SELECT estructura_atipica FROM partes").is_err());
        con.execute_batch("INSERT INTO assets(id, biblioteca, nombre_base, fecha, fecha_unix, mes, visto_en_lista) VALUES('A1', 'PrimarySync', 'IMG', 'f', 0, 'm', 1);
           INSERT INTO partes(asset_id, tipo, extension, tamano, checksum_apple, url, ruta, estado, sha256) VALUES('A1', 'original', 'JPG', 1, 'c', 'u', 'r', 'verificado', 's');").unwrap();
        let r = Registry::with_schema(con).unwrap();
        assert!(r.con.prepare("SELECT sha_pendiente FROM partes").is_ok());
        assert!(r.con.prepare("SELECT liberable, agregado_unix FROM assets").is_ok());
        let p = r.verified_parts().unwrap();
        assert!(!p[0].atypical_structure, "already verified stays standard");
        assert_eq!(r.summary().unwrap().atypical_structure, 0);
        // Idempotent.
        let r = Registry::with_schema(r.con).unwrap();
        assert_eq!(r.verified_parts().unwrap().len(), 1);
    }

    #[test]
    fn parts_registered_under_both_names_are_merged() {
        let part = |r: &Registry, kind: &str, state: &str, path: &str| {
            r.con.execute("INSERT INTO partes(asset_id, tipo, extension, tamano, checksum_apple, url, ruta, ruta_clave, estado, sha256)
                VALUES('A1', ?1, 'JPG', 10, 'c', 'u', ?2, ?2, ?3, 's')", params![kind, path, state]).unwrap();
        };
        for (old, new, stays) in [("verificado", "pendiente", "old"), ("verificado", "verificado", "new"), ("error", "pendiente", "new")] {
            let mut r = Registry::in_memory().unwrap();
            list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
            for (o, n) in [("editada", "edited"), ("alternativa", "alternative")] {
                part(&r, o, old, &format!("{o}-old"));
                part(&r, n, new, &format!("{n}-new"));
            }
            r.con.execute_batch("PRAGMA user_version = 0").unwrap();
            let r = Registry::with_schema(r.con).unwrap();
            let mut st = r.con.prepare("SELECT tipo, ruta FROM partes WHERE tipo <> 'original' ORDER BY tipo").unwrap();
            let rows: Vec<(String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
            assert_eq!(rows.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["alternative", "edited"]);
            assert!(rows.iter().all(|x| x.1.ends_with(stays)), "{old}/{new}: {rows:?}");
            let (p, s) = (r.progress().unwrap(), r.summary().unwrap());
            assert_eq!((p.parts, p.verified, p.verified_bytes), (s.parts, s.verified, s.verified_bytes));
        }
    }

    #[test]
    fn pending_sha_cleared_on_verify() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
        r.record_pending_sha("A1", Original, "abc", false).unwrap();
        assert_eq!(r.pending_parts(1000, None).unwrap()[0].pending_sha.as_deref(), Some("abc"));
        mark_copied(&mut r, "A1", Original);
        r.mark_for_redownload("A1", Original, "x").unwrap();
        assert_eq!(r.pending_parts(1000, None).unwrap()[0].pending_sha, None);
    }

    #[test]
    fn meta_save_read_delete() {
        let mut r = Registry::in_memory().unwrap();
        assert_eq!(r.read_meta("x").unwrap(), None);
        r.save_meta("x", "1").unwrap();
        r.save_meta("x", "2").unwrap();
        assert_eq!(r.read_meta("x").unwrap().as_deref(), Some("2"));
        r.delete_meta("x").unwrap();
        assert_eq!(r.read_meta("x").unwrap(), None);
    }

    #[test]
    fn summary_and_errors() {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10), (Live, 5)])], 100);
        mark_copied(&mut r, "A1", Original);
        r.record_failure("A1", Live, "HTTP 503", 1000).unwrap();
        let s = r.summary().unwrap();
        assert_eq!((s.assets, s.parts, s.verified, s.pending), (1, 2, 1, 1));
        assert_eq!((s.total_bytes, s.verified_bytes), (15, 10));
        let p = r.progress().unwrap();
        assert_eq!((p.parts, p.verified, p.with_error, p.total_bytes, p.verified_bytes), (2, 1, 0, 15, 10));
        assert_eq!(p.last_listing, r.list_mark().unwrap());
        assert_eq!(Registry::in_memory().unwrap().last_listing_assets().unwrap(), None);
        assert_eq!(r.last_listing_assets().unwrap(), Some(1));
        assert_eq!(r.errors(10).unwrap(), vec!["IMG_A1 (live): HTTP 503".to_string()]);
    }

    #[test]
    fn target_bytes_and_media_candidates_match_selection() {
        use crate::criteria::{select, Criteria, ReleaseMedia};
        let mut r = Registry::in_memory().unwrap();
        let mut mov = asset("V1", "PrimarySync", "2024-02-01T10:00:00-05:00", &[(Original, 800)]);
        mov.parts[0].extension = "MOV".into();
        let p_old = asset("P1", "PrimarySync", "2022-05-01T10:00:00-04:00", &[(Original, 100)]);
        let p_mid = asset("P2", "PrimarySync", "2025-03-01T10:00:00-05:00", &[(Original, 300)]);
        list_all(&mut r, &[mov, p_old, p_mid], 100);
        for id in ["V1", "P1", "P2"] {
            mark_copied(&mut r, id, Original);
        }
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-07T00:00:00Z").unwrap().timestamp();
        let inv = r.release_inventory().unwrap();

        let c_largest = Criteria::TargetBytes { bytes: 750, largest_first: true, media: ReleaseMedia::All };
        let rc = r.release_candidates_for(100, &c_largest, now).unwrap();
        assert_eq!(rc.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["V1"]);
        assert_eq!(rc.candidates.len() as u64, select(&inv, &c_largest, now).items);

        let c_oldest = Criteria::TargetBytes { bytes: 750, largest_first: false, media: ReleaseMedia::All };
        let rc = r.release_candidates_for(100, &c_oldest, now).unwrap();
        assert_eq!(rc.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["P1", "V1"]);
        assert_eq!(rc.candidates.len() as u64, select(&inv, &c_oldest, now).items);

        let c_photos = Criteria::PhotosOnly(30);
        let rc = r.release_candidates_for(100, &c_photos, now).unwrap();
        assert_eq!(rc.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["P1", "P2"]);
        assert_eq!(rc.candidates.len() as u64, select(&inv, &c_photos, now).items);
    }

    #[test]
    fn progress_cache_stays_exact_across_transitions() {
        let mut r = Registry::in_memory().unwrap();
        let assert_matches_summary = |r: &Registry| {
            let p = r.progress().unwrap();
            let s = r.summary().unwrap();
            assert_eq!(
                (p.parts, p.verified, p.with_error, p.total_bytes, p.verified_bytes),
                (s.parts, s.verified, s.with_error, s.total_bytes, s.verified_bytes)
            );
        };
        assert_matches_summary(&r);
        r.upsert_asset(&asset("A1", "PrimarySync", AUG, &[(Original, 100), (Live, 50)]), 1).unwrap();
        r.upsert_asset(&asset("A2", "PrimarySync", AUG, &[(Original, 200)]), 1).unwrap();
        assert_matches_summary(&r);

        r.mark_verified("A1", Original, "sha1").unwrap();
        assert_matches_summary(&r);

        // Push A1/Live to 'error' state (10 consecutive failures).
        for i in 0..10 {
            r.record_failure("A1", Live, "HTTP 500", 1000 + i).unwrap();
        }
        assert_eq!(r.progress().unwrap().with_error, 1);
        assert_matches_summary(&r);

        // Size change on verified part resets it to pending and updates total_bytes & verified_bytes.
        r.upsert_asset(&asset("A1", "PrimarySync", AUG, &[(Original, 180), (Live, 50)]), 2).unwrap();
        assert_eq!(r.progress().unwrap().verified, 0);
        assert_eq!(r.progress().unwrap().total_bytes, 430);
        assert_matches_summary(&r);

        // Mark verified again, then delete a part to exercise AFTER DELETE trigger.
        r.mark_verified("A2", Original, "sha2").unwrap();
        assert_matches_summary(&r);
        r.con.execute("DELETE FROM partes WHERE asset_id = 'A2'", []).unwrap();
        assert_matches_summary(&r);
    }
}
