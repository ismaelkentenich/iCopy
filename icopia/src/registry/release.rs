//! What may be deleted from iCloud, and what already was.
use anyhow::Result;
use crate::criteria::InventoryRow;
use crate::model::PERSONAL_LIBRARY;
use rusqlite::{OptionalExtension, params};
use std::collections::BTreeSet;
use super::{Registry, SavedPart, kind_from};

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

/// Summary of a past iCloud deletion session (restorable within Apple's 30-day window).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteSession {
    pub session: String,
    pub deleted_at: String,
    pub items: u64,
    pub bytes: u64,
}

/// Capture year filter: ?4 is a JSON list of years, or NULL for all.
const IN_YEARS: &str = "(?4 IS NULL OR CAST(substr(a.fecha, 1, 4) AS INTEGER) IN (SELECT value FROM json_each(?4)))";

/// Capture year-month filter: ?4 is a JSON list of "YYYY-MM" strings.
const IN_MONTHS: &str = "(substr(a.fecha, 1, 7) IN (SELECT value FROM json_each(?4)))";

const NOT_IN_MONTHS: &str = "(substr(a.fecha, 1, 7) NOT IN (SELECT value FROM json_each(?4)))";

pub(super) const VIDEO_PRED_SQL: &str = "EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND p.tipo = 'original' AND lower(p.extension) IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv'))";

const PHOTO_PRED_SQL: &str = "NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND p.tipo = 'original' AND lower(p.extension) IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv'))";

const ALL_ELIGIBLE_SQL: &str = "(?4 IS NULL)";

const VIDEOS_ONLY_SQL: &str = "(?4 IS NULL AND EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND p.tipo = 'original' AND lower(p.extension) IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv')))";

const PHOTOS_ONLY_SQL: &str = "(?4 IS NULL AND NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND p.tipo = 'original' AND lower(p.extension) IN ('mov', 'mp4', 'm4v', 'avi', '3gp', 'mkv')))";

/// Every part of asset `a` is recorded in the second copy with the same content.
const IN_SECOND_COPY: &str = "NOT EXISTS(SELECT 1 FROM partes p WHERE p.asset_id = a.id AND NOT EXISTS(
    SELECT 1 FROM segunda_copia s WHERE s.asset_id = p.asset_id AND s.sha256 = p.sha256
      AND s.tipo = CASE p.tipo WHEN 'alternativa' THEN 'alternative' WHEN 'editada' THEN 'edited' ELSE p.tipo END))";

impl Registry {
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
}
