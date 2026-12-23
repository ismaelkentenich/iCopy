//! Saved items for the Photos tab.
use anyhow::Result;
use rusqlite::params;
use super::{Registry, VERIFIED_PART};
use super::release::VIDEO_PRED_SQL;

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

impl Registry {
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
