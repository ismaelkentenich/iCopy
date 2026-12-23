//! Where photos come from: the real bridge or a fake source for tests.
use crate::model::{IcloudAlbum, IcloudAsset};
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum SourceError {
    SessionExpired,
    Credentials(String),
    Cancelled,
    Other(String),
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceError::SessionExpired => write!(f, "iCloud session expired (run `icopia login`)"),
            SourceError::Credentials(d) => write!(f, "credentials rejected: {d}"),
            SourceError::Cancelled => write!(f, "cancelled"),
            SourceError::Other(d) => write!(f, "{d}"),
        }
    }
}

impl std::error::Error for SourceError {}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct DeleteResult {
    pub deleted: Vec<String>,
    /// (id, reason)
    pub failed: Vec<(String, String)>,
}

pub trait IcloudSource: Send {
    /// Calls `on_asset` for each asset. If it returns `false`, stops with `Err(Cancelled)`.
    fn list(&mut self, on_asset: &mut dyn FnMut(IcloudAsset) -> bool) -> Result<usize, SourceError>;
    /// Re-requests only these ids from the last listing (fresh download URLs) and calls
    /// `on_asset` with each. Returns those no longer present (deleted or not listed).
    fn refresh(&mut self, ids: &[String], on_asset: &mut dyn FnMut(IcloudAsset) -> bool) -> Result<Vec<String>, SourceError>;
    /// Deletes (moves to "Recently Deleted") the ids from the last listing.
    fn delete(&mut self, ids: &[String]) -> Result<DeleteResult, SourceError>;
    /// Restores these ids from "Recently Deleted" (`deleted` holds restored ids).
    fn restore(&mut self, ids: &[String]) -> Result<DeleteResult, SourceError>;
    /// Albums created by the user. Fails if the source cannot read them.
    fn albums(&mut self, _on_album: &mut dyn FnMut(IcloudAlbum)) -> Result<(), SourceError> {
        Err(SourceError::Other("albums not supported".into()))
    }
}

/// In-memory source for tests.
#[derive(Debug, Default, Clone)]
pub struct FakeSource {
    pub assets: Vec<IcloudAsset>,
    pub deleted: Vec<String>,
    pub session_expired: bool,
    pub reject: Vec<String>,
    /// If false, `refresh` fails (like an older bridge without that command).
    pub can_refresh: bool,
    /// Version returned by `refresh` for these ids; otherwise the asset from `assets` with refreshed `e`.
    pub refreshed: Vec<IcloudAsset>,
    /// Ids reported missing by `refresh`.
    pub missing: Vec<String>,
    /// Ids requested in each `refresh` call.
    pub refreshes: Vec<Vec<String>>,
    /// "Recently Deleted": deleted items that can be restored.
    pub trash: Vec<IcloudAsset>,
    /// `delete` calls (0-indexed) where Apple "asks to wait": whole batch returns `apple_limit`.
    pub throttle_calls: Vec<u32>,
    /// Ids that return "retry" (TRY_AGAIN_LATER) the first time and then succeed.
    pub busy_once: Vec<String>,
    /// How many times `delete` was called.
    pub delete_calls: u32,
    /// User albums; `None` = this source cannot read them.
    pub albums: Option<Vec<IcloudAlbum>>,
}

/// Updates the `e=` (expiry) query parameter of a URL.
pub fn with_new_expiry(url: &str, e: i64) -> String {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let mut kv: Vec<String> = query.split('&').filter(|x| !x.is_empty() && !x.starts_with("e=")).map(String::from).collect();
    kv.push(format!("e={e}"));
    format!("{base}?{}", kv.join("&"))
}

impl IcloudSource for FakeSource {
    fn list(&mut self, on_asset: &mut dyn FnMut(IcloudAsset) -> bool) -> Result<usize, SourceError> {
        if self.session_expired {
            return Err(SourceError::SessionExpired);
        }
        for a in self.assets.clone() {
            if !on_asset(a) {
                return Err(SourceError::Cancelled);
            }
        }
        Ok(self.assets.len())
    }

    fn refresh(&mut self, ids: &[String], on_asset: &mut dyn FnMut(IcloudAsset) -> bool) -> Result<Vec<String>, SourceError> {
        self.refreshes.push(ids.to_vec());
        if self.session_expired {
            return Err(SourceError::SessionExpired);
        }
        if !self.can_refresh {
            return Err(SourceError::Other("unknown command: refresh".into()));
        }
        let e = chrono::Utc::now().timestamp() + 3600;
        let mut missing = vec![];
        for id in ids {
            let item = if self.missing.contains(id) {
                None
            } else if let Some(a) = self.refreshed.iter().find(|a| &a.id == id) {
                Some(a.clone())
            } else {
                self.assets.iter().find(|a| &a.id == id).map(|a| {
                    let mut a = a.clone();
                    for p in &mut a.parts {
                        p.url = with_new_expiry(&p.url, e);
                    }
                    a
                })
            };
            match item {
                Some(a) => {
                    if !on_asset(a) {
                        return Err(SourceError::Cancelled);
                    }
                }
                None => missing.push(id.clone()),
            }
        }
        Ok(missing)
    }

    fn delete(&mut self, ids: &[String]) -> Result<DeleteResult, SourceError> {
        if self.session_expired {
            return Err(SourceError::SessionExpired);
        }
        let call = self.delete_calls;
        self.delete_calls += 1;
        let mut r = DeleteResult::default();
        if self.throttle_calls.contains(&call) {
            r.failed = ids.iter().map(|i| (i.clone(), "apple_limit".into())).collect();
            return Ok(r);
        }
        for id in ids {
            if let Some(k) = self.busy_once.iter().position(|x| x == id) {
                self.busy_once.remove(k);
                r.failed.push((id.clone(), "retry".into()));
            } else if self.reject.contains(id) {
                r.failed.push((id.clone(), "retry".into()));
            } else {
                self.deleted.push(id.clone());
                if let Some(i) = self.assets.iter().position(|a| &a.id == id) {
                    self.trash.push(self.assets.remove(i));
                }
                r.deleted.push(id.clone());
            }
        }
        Ok(r)
    }

    fn albums(&mut self, on_album: &mut dyn FnMut(IcloudAlbum)) -> Result<(), SourceError> {
        let Some(albums) = &self.albums else { return Err(SourceError::Other("unknown command: albums".into())) };
        albums.iter().cloned().for_each(on_album);
        Ok(())
    }

    fn restore(&mut self, ids: &[String]) -> Result<DeleteResult, SourceError> {
        if self.session_expired {
            return Err(SourceError::SessionExpired);
        }
        let mut r = DeleteResult::default();
        for id in ids {
            match self.trash.iter().position(|a| &a.id == id) {
                Some(i) => {
                    self.assets.push(self.trash.remove(i));
                    r.deleted.push(id.clone());
                }
                None => r.failed.push((id.clone(), "not_in_recently_deleted".into())),
            }
        }
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(id: &str) -> IcloudAsset {
        IcloudAsset {
            id: id.into(),
            library: "PrimarySync".into(),
            base_name: id.into(),
            date: "2026-08-10T19:37:18-04:00".into(),
            added_date: None,
            releasable: true,
            favorite: false,
            hidden: false,
            parts: vec![],
        }
    }

    #[test]
    fn fake_lists_and_cancels() {
        let mut f = FakeSource { assets: vec![asset("A"), asset("B")], ..Default::default() };
        let mut seen = vec![];
        assert_eq!(f.list(&mut |a| { seen.push(a.id); true }), Ok(2));
        assert_eq!(seen, vec!["A", "B"]);
        assert_eq!(f.list(&mut |_| false), Err(SourceError::Cancelled));
    }

    #[test]
    fn fake_deletes_and_rejects() {
        let mut f = FakeSource { assets: vec![asset("A"), asset("B")], reject: vec!["B".into()], ..Default::default() };
        let r = f.delete(&["A".into(), "B".into()]).unwrap();
        assert_eq!(r.deleted, vec!["A"]);
        assert_eq!(r.failed, vec![("B".into(), "retry".into())]);
        assert_eq!(f.deleted, vec!["A"]);
    }

    #[test]
    fn fake_expired() {
        let mut f = FakeSource { session_expired: true, ..Default::default() };
        assert_eq!(f.list(&mut |_| true), Err(SourceError::SessionExpired));
    }

    #[test]
    fn fake_refreshes_with_new_url_and_missing() {
        use crate::model::{IcloudPart, PartKind};
        let mut a = asset("A");
        a.parts.push(IcloudPart { kind: PartKind::Original, size: 1, url: "http://x/p?e=100&k=v".into(), extension: "JPG".into(), checksum: "c".into() });
        let mut f = FakeSource { assets: vec![a], can_refresh: true, missing: vec!["Z".into()], ..Default::default() };
        let mut got = vec![];
        let missing = f.refresh(&["A".into(), "Z".into()], &mut |x| { got.push(x); true }).unwrap();
        assert_eq!(missing, vec!["Z"]);
        assert_eq!(got.len(), 1);
        assert!(got[0].parts[0].url.contains("k=v") && !got[0].parts[0].url.contains("e=100"));
        assert_eq!(f.refreshes, vec![vec!["A", "Z"]]);
    }
}
