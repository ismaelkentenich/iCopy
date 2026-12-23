//! What is recorded in the second copy.
use anyhow::Result;
use crate::model::PartKind;
use rusqlite::params;
use super::{Registry, SavedPart, VERIFIED_PART, saved_from_row};
use super::catalog::STILL_IN_ICLOUD;

/// How much is in the second copy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SecondCopyStats {
    pub files: u64,
    pub total: u64,
}

const SECOND_COPY_JOIN: &str = "LEFT JOIN segunda_copia s ON s.asset_id = p.asset_id AND s.sha256 = p.sha256
     AND s.tipo = CASE p.tipo WHEN 'alternativa' THEN 'alternative' WHEN 'editada' THEN 'edited' ELSE p.tipo END";

impl Registry {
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
}
