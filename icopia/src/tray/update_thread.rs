//! Checks for updates 1 minute after startup and every 24h (or on menu request);
//! downloads and verifies in background and notifies the main loop.
use crate::release_progress::{ReleaseProgress, Situation};
use crate::updater;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum UpdateEvent {
    /// Package downloaded with valid signature, ready to install.
    Ready { version: String, package: PathBuf },
    /// Response to a manual check from the menu.
    UpToDate,
    Error(String),
}

/// `check_now`: each message triggers an immediate check (manual: also notifies if up-to-date or error).
pub fn spawn(check_now: Receiver<()>, dir: PathBuf, emit: impl Fn(UpdateEvent) + Send + 'static) {
    std::thread::spawn(move || {
        let http = reqwest::blocking::Client::builder().timeout(Duration::from_secs(600)).build().expect("HTTP client");
        let mut wait = Duration::from_secs(60);
        let mut already_ready: Option<String> = None;
        loop {
            let manual = match check_now.recv_timeout(wait) {
                Ok(()) => true,
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            wait = Duration::from_secs(24 * 3600);
            match updater::check(&http) {
                Ok(Some(p)) if already_ready.as_deref() == Some(&p.version.to_string()) => {
                    if manual {
                        emit(UpdateEvent::Ready { version: p.version.to_string(), package: dir.join(&p.name) });
                    }
                }
                Ok(Some(p)) => match updater::download(&http, &p, &dir) {
                    Ok(package) => {
                        already_ready = Some(p.version.to_string());
                        emit(UpdateEvent::Ready { version: p.version.to_string(), package });
                    }
                    Err(e) if manual => emit(UpdateEvent::Error(format!("{e:#}"))),
                    Err(_) => {}
                },
                Ok(None) if manual => emit(UpdateEvent::UpToDate),
                Err(e) if manual => emit(UpdateEvent::Error(format!("{e:#}"))),
                _ => {}
            }
        }
    });
}

/// Is a "free space" operation alive (another process or the wizard)? Waiting for confirmation
/// also counts: the user is mid-flow. An interrupted one (no heartbeat) no longer counts.
pub fn is_releasing(p: Option<&ReleaseProgress>, now: i64) -> bool {
    matches!(p.and_then(|p| p.situation(now)), Some(Situation::InProgress | Situation::Confirming))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release_progress::{ReleasePhase, EXPIRE_SECS};

    fn progress(phase: ReleasePhase, updated: i64) -> ReleaseProgress {
        let mut p = ReleaseProgress::new(30, 1000);
        p.phase = phase;
        p.updated_unix = updated;
        p
    }

    #[test]
    fn only_counts_live_release() {
        let now = 2000;
        assert!(!is_releasing(None, now));
        for phase in [ReleasePhase::Listing, ReleasePhase::Reverifying, ReleasePhase::Deleting, ReleasePhase::Confirming] {
            assert!(is_releasing(Some(&progress(phase, now - 5)), now), "{phase:?} recent");
        }
        assert!(!is_releasing(Some(&progress(ReleasePhase::Deleting, now - EXPIRE_SECS - 1)), now), "interrupted");
        assert!(!is_releasing(Some(&progress(ReleasePhase::Confirming, now - EXPIRE_SECS - 1)), now), "abandoned");
        assert!(!is_releasing(Some(&progress(ReleasePhase::Finished, now - 5)), now));
        assert!(!is_releasing(Some(&progress(ReleasePhase::Failed, now - 5)), now));
    }
}
