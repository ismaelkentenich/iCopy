//! Albums, the catalog that goes next to the photos, and rebuilding the registry from the folder.
use anyhow::{Context, Result};
use crate::layout;
use crate::model::{IcloudAlbum, PartKind};
use rusqlite::params;
use std::collections::BTreeSet;
use super::{Registry, SavedPart, VERIFIED_PART, saved_from_row};
use super::queue::TIPO_RANK_SQL;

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

/// Ids in the last listing that were not freed.
pub(super) const STILL_IN_ICLOUD: &str = "SELECT id FROM assets WHERE borrado_icloud IS NULL
    AND visto_en_lista = CAST((SELECT valor FROM meta WHERE clave = 'marca_lista') AS INTEGER)";

impl Registry {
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
}
