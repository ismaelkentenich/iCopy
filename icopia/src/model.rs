//! Types received from the iCloud bridge.
use serde::{Deserialize, Serialize};

pub const PERSONAL_LIBRARY: &str = "PrimarySync";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartKind {
    Original,
    Live,
    /// The other half of a RAW+JPEG pair (resOriginalAlt).
    Alternative,
    Edited,
}

impl PartKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PartKind::Original => "original",
            PartKind::Live => "live",
            PartKind::Alternative => "alternative",
            PartKind::Edited => "edited",
        }
    }

    pub fn parse(s: &str) -> Option<PartKind> {
        match s {
            "original" => Some(PartKind::Original),
            "live" => Some(PartKind::Live),
            "alternative" => Some(PartKind::Alternative),
            "edited" => Some(PartKind::Edited),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IcloudPart {
    pub kind: PartKind,
    pub size: u64,
    pub url: String,
    pub extension: String,
    pub checksum: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IcloudAsset {
    pub id: String,
    pub library: String,
    pub base_name: String,
    /// RFC 3339 in local time with offset, e.g. "2026-08-10T19:37:18-04:00".
    pub date: String,
    /// When it was added to the library (RFC 3339). The "keep N days" window uses the more
    /// recent between this and `date`.
    #[serde(default)]
    pub added_date: Option<String>,
    /// false if iCloud stores data for this asset that icopia does not copy: never deleted from iCloud.
    /// The real bridge always sends it; the default is only for compatibility.
    #[serde(default = "default_true")]
    pub releasable: bool,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub hidden: bool,
    pub parts: Vec<IcloudPart>,
}

/// Album created by the user, with the ids of its items.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IcloudAlbum {
    pub id: String,
    /// With its folders, if any: `Trips/2024/Lisbon`.
    pub name: String,
    pub library: String,
    pub items: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_asset_from_bridge() {
        let j = r#"{"id":"A1","library":"PrimarySync","base_name":"IMG_0001",
            "date":"2026-08-10T19:37:18-04:00","parts":[
            {"kind":"original","size":10,"url":"http://x/1","extension":"HEIC","checksum":"c"},
            {"kind":"live","size":5,"url":"http://x/2","extension":"MOV","checksum":"d"}]}"#;
        let a: IcloudAsset = serde_json::from_str(j).unwrap();
        assert_eq!(a.parts[0].size, 10);
        assert_eq!(a.parts[1].kind, PartKind::Live);
        assert!(a.releasable, "without field it is assumed releasable (compatibility)");
        assert_eq!(a.added_date, None);
    }

    #[test]
    fn deserializes_alternative_and_non_releasable() {
        let j = r#"{"id":"A1","library":"PrimarySync","base_name":"IMG_0001","releasable":false,
            "added_date":"2026-09-01T10:00:00-04:00",
            "date":"2026-08-10T19:37:18-04:00","parts":[
            {"kind":"alternative","size":10,"url":"http://x/1","extension":"DNG","checksum":"c"}]}"#;
        let a: IcloudAsset = serde_json::from_str(j).unwrap();
        assert_eq!(a.parts[0].kind, PartKind::Alternative);
        assert!(!a.releasable);
        assert_eq!(a.added_date.as_deref(), Some("2026-09-01T10:00:00-04:00"));
    }

    #[test]
    fn part_kind_roundtrip() {
        for t in [PartKind::Original, PartKind::Live, PartKind::Alternative, PartKind::Edited] {
            assert_eq!(PartKind::parse(t.as_str()), Some(t));
        }
        assert_eq!(PartKind::parse("x"), None);
    }
}
