//! Totals for the interface.
use anyhow::Result;
use rusqlite::params;
use super::{INCOMPLETE, NOT_SKIPPED, Registry, SKIP_HIDDEN_KEY};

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

impl Registry {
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
