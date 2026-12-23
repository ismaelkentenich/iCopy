//! Persistent registry (SQLite at <dest>\.icopia\registro.db).
use crate::model::PartKind;
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

mod catalog;
mod gallery;
mod queue;
mod release;
mod second_copy;
mod stats;

pub use catalog::{CatalogAsset, CatalogPart};
pub use gallery::{GalleryItem, GalleryQuery};
use queue::periods_to_json;
pub use queue::{retry_backoff, PartJob, PendingCursor};
pub use release::{Candidate, DeleteSession, Eligible, ReleaseCandidates};
pub use second_copy::SecondCopyStats;
pub use stats::{PeriodAvailability, Progress, Summary};

pub struct Registry {
    con: Connection,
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

const VERIFIED_PART: &str = "p.estado = 'verificado' AND p.ruta IS NOT NULL AND p.sha256 IS NOT NULL";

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

/// Present when hidden photos are not to be downloaded (see `set_skip_hidden`).
const SKIP_HIDDEN_KEY: &str = "sin_ocultas";
/// Asset `a` is not a hidden photo left out by choice.
const NOT_SKIPPED: &str = "(a.oculto = 0 OR NOT EXISTS(SELECT 1 FROM meta WHERE clave = 'sin_ocultas'))";
/// Assets with something left to copy. Reads only those, through the index on `estado`.
const INCOMPLETE: &str = "(SELECT asset_id FROM partes WHERE estado < 'verificado' OR estado > 'verificado')";

const IN_LAST_LIST: &str = "a.visto_en_lista = CAST((SELECT valor FROM meta WHERE clave = 'marca_lista') AS INTEGER)";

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
}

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
mod tests;
