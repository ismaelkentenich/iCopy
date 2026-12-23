//! `iCopy-catalog.json`: readable list of the backup (dates, favorites, albums, files) next to the photos.
//! It does not depend on iCopy to be useful, and the registry can be rebuilt from it.
use crate::layout;
use crate::mirror::write_atomic;
use crate::model::{IcloudAlbum, PartKind};
use crate::registry::{CatalogAsset, CatalogPart, Registry, SavedPart};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const FILE: &str = "iCopy-catalog.json";
const VERSION: u32 = 1;
const META_KEY: &str = "catalogo_sha";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub version: u32,
    #[serde(default)]
    pub albums: Vec<IcloudAlbum>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub date: String,
    pub library: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_unix: Option<i64>,
    #[serde(default)]
    pub releasable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_from_icloud: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_session: Option<String>,
    pub files: Vec<File>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct File {
    pub kind: PartKind,
    /// With `/`, relative to the folder of this catalog.
    pub path: String,
    pub size: u64,
    pub extension: String,
    pub sha256: String,
    #[serde(default)]
    pub icloud_checksum: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub atypical: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unproven: bool,
}

impl Catalog {
    pub fn from_registry(reg: &Registry) -> Result<Catalog> {
        let items = reg.catalog_assets()?.into_iter().map(|a| Item {
            id: a.id,
            name: a.base_name,
            date: a.date,
            library: a.library,
            favorite: a.favorite,
            hidden: a.hidden,
            added_unix: a.added_unix,
            releasable: a.releasable,
            deleted_from_icloud: a.deleted,
            release_session: a.delete_session,
            files: a.parts.into_iter().map(|p| File {
                kind: p.saved.kind,
                path: p.saved.path.replace('\\', "/"),
                size: p.saved.size,
                extension: p.saved.extension,
                sha256: p.saved.sha256,
                icloud_checksum: p.checksum,
                atypical: p.saved.atypical_structure,
                unproven: p.unproven,
            }).collect(),
        });
        Ok(Catalog { version: VERSION, items: items.collect(), albums: reg.albums()? })
    }

    pub fn read(path: &Path) -> Result<Catalog> {
        let c: Catalog = serde_json::from_slice(&std::fs::read(path)?).with_context(|| format!("reading {}", path.display()))?;
        anyhow::ensure!(c.version <= VERSION, "{} was written by a newer version of iCopy", path.display());
        Ok(c)
    }

    /// One item per line: easy to read, search and compare.
    fn to_json(&self) -> Result<Vec<u8>> {
        let lines = |v: Vec<String>| if v.is_empty() { String::new() } else { format!("\n{}\n", v.join(",\n")) };
        let albums = self.albums.iter().map(serde_json::to_string).collect::<Result<Vec<_>, _>>()?;
        let items = self.items.iter().map(serde_json::to_string).collect::<Result<Vec<_>, _>>()?;
        Ok(format!("{{\"version\":{},\"albums\":[{}],\"items\":[{}]}}\n", self.version, lines(albums), lines(items)).into_bytes())
    }

    /// Adds to the registry whatever it does not have yet. Returns how many items were added or already there.
    pub fn import(self, reg: &mut Registry) -> Result<usize> {
        let mut n = 0;
        for i in self.items {
            let parts: Vec<CatalogPart> = i.files.into_iter().filter(|f| safe_path(&f.path) && f.sha256.len() == 64).map(|f| CatalogPart {
                saved: SavedPart {
                    asset_id: i.id.clone(),
                    kind: f.kind,
                    path: f.path.replace('/', "\\"),
                    size: f.size,
                    extension: f.extension,
                    sha256: f.sha256,
                    atypical_structure: f.atypical,
                },
                checksum: f.icloud_checksum,
                unproven: f.unproven,
            }).collect();
            if parts.is_empty() || layout::parse_date(&i.date).is_err() {
                continue;
            }
            reg.import_asset(&CatalogAsset {
                id: i.id,
                library: i.library,
                base_name: i.name,
                date: i.date,
                added_unix: i.added_unix,
                releasable: i.releasable,
                favorite: i.favorite,
                hidden: i.hidden,
                deleted: i.deleted_from_icloud,
                delete_session: i.release_session,
                parts,
            })?;
            n += 1;
        }
        for a in &self.albums {
            reg.save_album(a)?;
        }
        Ok(n)
    }
}

/// Relative and without leaving the folder.
fn safe_path(p: &str) -> bool {
    !p.is_empty() && !p.contains(':') && !p.starts_with(['/', '\\']) && !p.split(['/', '\\']).any(|c| c.is_empty() || c == "." || c == "..")
}

/// Writes the catalog if something changed since the last time. `true` = written.
pub fn save(dest: &Path, reg: &mut Registry) -> Result<bool> {
    let json = Catalog::from_registry(reg)?.to_json()?;
    let sha = hex::encode(Sha256::digest(&json));
    let path = dest.join(FILE);
    if path.is_file() && reg.read_meta(META_KEY)?.as_deref() == Some(&sha) {
        return Ok(false);
    }
    write_atomic(&path, &json)?;
    reg.save_meta(META_KEY, &sha)?;
    Ok(true)
}
