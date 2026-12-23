//! What is left to download, and how each file is going.
use anyhow::{Context, Result};
use crate::layout;
use crate::model::{IcloudAsset, PartKind};
use rusqlite::{OptionalExtension, params};
use std::collections::BTreeSet;
use super::{IN_LAST_LIST, NOT_SKIPPED, Registry, kind_from};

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

/// Keyset cursor for streaming pending parts in bounded batches without loading all URLs into RAM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCursor {
    pub fecha_unix: i64,
    pub asset_id: String,
    pub tipo_rank: i64,
}

pub(super) const TIPO_RANK_SQL: &str =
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

pub(super) fn periods_to_json(periods: Option<&BTreeSet<(i32, u8)>>) -> Option<String> {
    periods.map(|set| {
        let ym: Vec<String> = set.iter().map(|(y, m)| format!("{y:04}-{m:02}")).collect();
        serde_json::to_string(&ym).expect("periods as JSON")
    })
}

impl Registry {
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
}
