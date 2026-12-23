//! "Free space" progress stored in the registry (`meta` table, key `liberar_progreso`),
//! so the tray can display it even when deletion is driven by another process (`icopia free`).
use crate::registry::Registry;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

pub const KEY: &str = "liberar_progreso";
/// Without updates for this long, an in-progress release is considered interrupted.
pub const EXPIRE_SECS: i64 = 120;
/// The final summary (or interruption notice) is shown for one day.
pub const SUMMARY_SECS: i64 = 24 * 3600;
/// At most two writes per second (plus phase transitions and completion).
const EVERY_MS: u128 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleasePhase {
    #[serde(alias = "listando")]
    Listing,
    #[serde(alias = "reverificando")]
    Reverifying,
    /// Plan ready: waiting for the user to confirm.
    #[serde(alias = "confirmando")]
    Confirming,
    #[serde(alias = "borrando")]
    Deleting,
    #[serde(alias = "terminado")]
    Finished,
    #[serde(alias = "fallido")]
    Failed,
}

impl ReleasePhase {
    pub fn is_terminal(self) -> bool {
        matches!(self, ReleasePhase::Finished | ReleasePhase::Failed)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseProgress {
    // The other names are those of version 0.3.0.
    #[serde(alias = "fase")]
    pub phase: ReleasePhase,
    #[serde(alias = "hechos")]
    pub done: u64,
    pub total: u64,
    #[serde(alias = "bytes_hechos")]
    pub bytes_done: u64,
    pub bytes_total: u64,
    #[serde(alias = "inicio_unix")]
    pub started_unix: i64,
    #[serde(alias = "actualizado_unix")]
    pub updated_unix: i64,
    #[serde(alias = "borrados")]
    pub deleted: u64,
    #[serde(alias = "fallidos")]
    pub failed: u64,
    #[serde(alias = "dias")]
    pub days: u32,
    /// Items per second in the current phase (moving window), if already measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(alias = "por_seg")]
    pub per_sec: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Deletion paused (by request): still alive, not advancing.
    #[serde(default)]
    #[serde(alias = "en_pausa")]
    pub paused: bool,
    /// Ended because it was cancelled (after the current batch).
    #[serde(default)]
    #[serde(alias = "cancelado")]
    pub cancelled: bool,
    /// Release session identifier (for restoring).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(alias = "sesion")]
    pub session: Option<String>,
    /// Apple asked to wait: resumes at this time (unix).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(alias = "espera_hasta")]
    pub wait_until: Option<i64>,
}

/// How a saved progress record should be displayed now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Situation {
    InProgress,
    Confirming,
    Finished,
    Failed,
    /// In progress per registry, but no heartbeat for more than `EXPIRE_SECS` (process closed or crashed).
    Interrupted,
}

impl ReleaseProgress {
    pub fn new(days: u32, now: i64) -> ReleaseProgress {
        ReleaseProgress {
            phase: ReleasePhase::Listing,
            done: 0,
            total: 0,
            bytes_done: 0,
            bytes_total: 0,
            started_unix: now,
            updated_unix: now,
            deleted: 0,
            failed: 0,
            days,
            per_sec: None,
            error: None,
            paused: false,
            cancelled: false,
            session: None,
            wait_until: None,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("progress JSON")
    }

    /// `None` if the text is not valid progress (e.g. from another version).
    pub fn from_json(s: &str) -> Option<ReleaseProgress> {
        serde_json::from_str(s).ok()
    }

    /// `None` = nothing to show (summary expired, or confirmation abandoned).
    pub fn situation(&self, now: i64) -> Option<Situation> {
        let age = now - self.updated_unix;
        match self.phase {
            ReleasePhase::Finished if age < SUMMARY_SECS => Some(Situation::Finished),
            ReleasePhase::Failed if age < SUMMARY_SECS => Some(Situation::Failed),
            ReleasePhase::Finished | ReleasePhase::Failed => None,
            // Nothing deleted yet: if the console closed, nothing to show.
            ReleasePhase::Confirming if age <= EXPIRE_SECS => Some(Situation::Confirming),
            ReleasePhase::Confirming => None,
            _ if age <= EXPIRE_SECS => Some(Situation::InProgress),
            _ if age < SUMMARY_SECS => Some(Situation::Interrupted),
            _ => None,
        }
    }

    /// Seconds remaining based on measured rate (`None` without rate or total).
    pub fn remaining_secs(&self) -> Option<u64> {
        let v = self.per_sec.filter(|v| *v > 0.0)?;
        (self.total > 0 && self.done < self.total).then(|| ((self.total - self.done) as f64 / v).round() as u64)
    }

    /// Fraction completed (0–1); `None` if total is unknown.
    pub fn fraction(&self) -> Option<f64> {
        (self.total > 0).then(|| (self.done as f64 / self.total as f64).clamp(0.0, 1.0))
    }
}

/// Reads saved progress (or `None` if missing or unreadable).
pub fn read(reg: &Registry) -> Option<ReleaseProgress> {
    reg.read_meta(KEY).ok().flatten().and_then(|s| ReleaseProgress::from_json(&s))
}

/// Rate (units per second) over a moving window of samples (seconds, count).
#[derive(Debug, Default)]
pub struct Rate {
    samples: VecDeque<(f64, u64)>,
}

impl Rate {
    pub const WINDOW: f64 = 60.0;
    /// Minimum measured span required to report a rate.
    pub const MIN_SPAN: f64 = 5.0;

    pub fn record(&mut self, t: f64, n: u64) {
        if self.samples.back().is_some_and(|&(_, m)| n < m) {
            self.samples.clear();
        }
        self.samples.push_back((t, n));
        while self.samples.len() > 2 && t - self.samples[1].0 >= Self::WINDOW {
            self.samples.pop_front();
        }
    }

    pub fn per_sec(&self) -> Option<f64> {
        let (&(t0, n0), &(t1, n1)) = (self.samples.front()?, self.samples.back()?);
        (t1 - t0 >= Self::MIN_SPAN && n1 > n0).then(|| (n1 - n0) as f64 / (t1 - t0))
    }

    pub fn reset(&mut self) {
        self.samples.clear();
    }
}

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Records release progress in the registry. A write failure never stops deletion:
/// it only leaves the tray without updates.
pub struct Tracker<'a> {
    reg: &'a Mutex<Registry>,
    p: ReleaseProgress,
    last_write: Option<Instant>,
    t0: Instant,
    rate: Rate,
}

impl<'a> Tracker<'a> {
    /// Starts a new release (phase "listing").
    pub fn start(reg: &'a Mutex<Registry>, days: u32) -> Tracker<'a> {
        let mut s = Tracker { reg, p: ReleaseProgress::new(days, now_unix()), last_write: None, t0: Instant::now(), rate: Rate::default() };
        s.write();
        s
    }

    /// Continues the active release (same start time) or starts a new one if none is alive.
    pub fn resume(reg: &'a Mutex<Registry>, days: Option<u32>) -> Tracker<'a> {
        let now = now_unix();
        let prev = read(&reg.lock().unwrap())
            .filter(|p| matches!(p.situation(now), Some(Situation::InProgress | Situation::Confirming)));
        let mut p = match prev {
            Some(p) => ReleaseProgress { days: days.unwrap_or(p.days), ..ReleaseProgress::new(p.days, p.started_unix) },
            None => ReleaseProgress::new(days.unwrap_or(0), now),
        };
        p.updated_unix = now;
        Tracker { reg, p, last_write: None, t0: Instant::now(), rate: Rate::default() }
    }

    pub fn progress(&self) -> &ReleaseProgress {
        &self.p
    }

    /// Changes phase (always written).
    pub fn phase(&mut self, phase: ReleasePhase, total: u64, bytes_total: u64) {
        self.p.phase = phase;
        self.p.total = total;
        self.p.bytes_total = bytes_total;
        self.p.done = 0;
        self.p.bytes_done = 0;
        self.p.per_sec = None;
        self.rate.reset();
        self.rate.record(self.t0.elapsed().as_secs_f64(), 0);
        self.write();
    }

    /// Progress within the phase (written at most twice per second).
    pub fn advance(&mut self, done: u64, bytes_done: u64) {
        self.p.done = done;
        self.p.bytes_done = bytes_done;
        self.rate.record(self.t0.elapsed().as_secs_f64(), done);
        self.p.per_sec = self.rate.per_sec();
        if self.last_write.is_none_or(|t| t.elapsed().as_millis() >= EVERY_MS) {
            self.write();
        }
    }

    pub fn count(&mut self, deleted: u64, failed: u64) {
        self.p.deleted = deleted;
        self.p.failed = failed;
    }

    /// End of deletion (`cancelled`: stopped by request before finishing).
    pub fn finish(&mut self, cancelled: bool) {
        self.p.phase = ReleasePhase::Finished;
        self.p.per_sec = None;
        self.p.paused = false;
        self.p.cancelled = cancelled;
        self.write();
    }

    /// Enters or exits pause (always written; while paused, repeat as a heartbeat).
    pub fn pause(&mut self, yes: bool) {
        self.p.paused = yes;
        if yes {
            self.p.per_sec = None;
            self.rate.reset();
        }
        self.write();
    }

    /// Apple asked to wait until `until` (unix); 0 = no longer waiting. Always written.
    pub fn wait_apple(&mut self, until: i64) {
        self.p.wait_until = (until > 0).then_some(until);
        if until > 0 {
            self.p.per_sec = None;
            self.rate.reset();
        }
        self.write();
    }

    /// Refreshes timestamp only (heartbeat during a long wait).
    pub fn heartbeat(&mut self) {
        self.write();
    }

    pub fn session(&mut self, session: &str) {
        self.p.session = Some(session.to_string());
    }

    pub fn fail(&mut self, reason: &str) {
        self.p.phase = ReleasePhase::Failed;
        self.p.per_sec = None;
        self.p.error = Some(reason.chars().take(200).collect());
        self.write();
    }

    /// Nothing will be deleted (cancelled or nothing to delete): tray shows nothing.
    pub fn discard(self) {
        let _ = self.reg.lock().unwrap().delete_meta(KEY);
    }

    fn write(&mut self) {
        self.p.updated_unix = now_unix();
        self.last_write = Some(Instant::now());
        let _ = self.reg.lock().unwrap().save_meta(KEY, &self.p.to_json());
    }
}

/// Refreshes the timestamp of the in-progress release without changing anything else (e.g. while awaiting confirmation).
pub fn heartbeat(reg: &Mutex<Registry>) {
    let mut r = reg.lock().unwrap();
    if let Some(mut p) = read(&r).filter(|p| !p.phase.is_terminal()) {
        p.updated_unix = now_unix();
        let _ = r.save_meta(KEY, &p.to_json());
    }
}

/// Marks the in-progress release as failed, if any (e.g. after an error before deletion).
pub fn mark_failed(reg: &Mutex<Registry>, reason: &str) {
    let Some(p) = read(&reg.lock().unwrap()).filter(|p| !p.phase.is_terminal()) else { return };
    Tracker { reg, p, last_write: None, t0: Instant::now(), rate: Rate::default() }.fail(reason);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(phase: ReleasePhase, updated: i64) -> ReleaseProgress {
        ReleaseProgress { phase, updated_unix: updated, ..ReleaseProgress::new(30, 0) }
    }

    #[test]
    fn json_roundtrip_and_format() {
        let mut a = p(ReleasePhase::Deleting, 100);
        a.done = 2350;
        a.total = 11029;
        a.per_sec = Some(2.5);
        let s = a.to_json();
        assert!(s.contains("\"phase\":\"deleting\""), "{s}");
        assert!(!s.contains("error"), "{s}");
        assert_eq!(ReleaseProgress::from_json(&s), Some(a));
        assert_eq!(ReleaseProgress::from_json("{garbage"), None);
        // Optional fields absent (another version).
        let min = r#"{"phase":"finished","done":1,"total":1,"bytes_done":5,"bytes_total":5,"started_unix":1,"updated_unix":2,"deleted":1,"failed":0,"days":30}"#;
        assert_eq!(ReleaseProgress::from_json(min).unwrap().phase, ReleasePhase::Finished);
    }

    #[test]
    fn situation_expiry_and_interruption() {
        let now = 1_000_000;
        assert_eq!(p(ReleasePhase::Deleting, now - 10).situation(now), Some(Situation::InProgress));
        assert_eq!(p(ReleasePhase::Deleting, now - EXPIRE_SECS).situation(now), Some(Situation::InProgress));
        assert_eq!(p(ReleasePhase::Deleting, now - EXPIRE_SECS - 1).situation(now), Some(Situation::Interrupted));
        assert_eq!(p(ReleasePhase::Listing, now - 600).situation(now), Some(Situation::Interrupted));
        assert_eq!(p(ReleasePhase::Deleting, now - SUMMARY_SECS).situation(now), None);
        assert_eq!(p(ReleasePhase::Confirming, now - 30).situation(now), Some(Situation::Confirming));
        assert_eq!(p(ReleasePhase::Confirming, now - 600).situation(now), None, "console closed without confirming");
        assert_eq!(p(ReleasePhase::Finished, now - 3600).situation(now), Some(Situation::Finished));
        assert_eq!(p(ReleasePhase::Finished, now - SUMMARY_SECS).situation(now), None);
        assert_eq!(p(ReleasePhase::Failed, now - 60).situation(now), Some(Situation::Failed));
    }

    #[test]
    fn remaining_time_and_fraction() {
        let mut a = p(ReleasePhase::Deleting, 0);
        assert_eq!((a.remaining_secs(), a.fraction()), (None, None));
        a.total = 11029;
        a.done = 2350;
        assert_eq!(a.remaining_secs(), None, "no rate measured");
        a.per_sec = Some(10.0);
        assert_eq!(a.remaining_secs(), Some(868));
        assert!((a.fraction().unwrap() - 2350.0 / 11029.0).abs() < 1e-9);
        a.done = a.total;
        assert_eq!(a.remaining_secs(), None);
    }

    #[test]
    fn rate_moving_window() {
        let mut r = Rate::default();
        r.record(0.0, 0);
        r.record(3.0, 150);
        assert_eq!(r.per_sec(), None, "less than 5s measured");
        r.record(10.0, 500);
        assert_eq!(r.per_sec(), Some(50.0));
        // Drops to 10/s: old samples leave the window.
        for t in 1..=12 {
            r.record(10.0 + t as f64 * 10.0, 500 + t * 100);
        }
        assert_eq!(r.per_sec(), Some(10.0));
        r.record(200.0, 5);
        assert_eq!(r.per_sec(), None, "counter going backwards resets");
    }

    #[test]
    fn tracker_continues_same_release_and_discards() {
        let reg = Mutex::new(Registry::in_memory().unwrap());
        let mut s = Tracker::start(&reg, 30);
        let start = s.progress().started_unix;
        s.advance(10, 0);
        assert_eq!(read(&reg.lock().unwrap()).unwrap().done, 0, "right after a write, advance throttles");
        std::thread::sleep(std::time::Duration::from_millis(550));
        s.advance(20, 0);
        let loaded = read(&reg.lock().unwrap()).unwrap();
        assert_eq!((loaded.phase, loaded.done), (ReleasePhase::Listing, 20));
        let mut s = Tracker::resume(&reg, None);
        assert_eq!((s.progress().started_unix, s.progress().days), (start, 30));
        s.phase(ReleasePhase::Confirming, 3, 9);
        s.discard();
        assert_eq!(read(&reg.lock().unwrap()), None);
        // After a terminal state, the next one starts fresh.
        let mut s = Tracker::start(&reg, 7);
        s.finish(false);
        mark_failed(&reg, "x");
        assert_eq!(read(&reg.lock().unwrap()).unwrap().phase, ReleasePhase::Finished, "terminal state is not overwritten");
        let s = Tracker::resume(&reg, Some(5));
        assert_eq!(s.progress().days, 5);
    }

    #[test]
    fn mark_failed_preserves_progress() {
        let reg = Mutex::new(Registry::in_memory().unwrap());
        let mut s = Tracker::start(&reg, 30);
        s.phase(ReleasePhase::Deleting, 100, 1000);
        s.count(40, 2);
        std::thread::sleep(std::time::Duration::from_millis(550));
        s.advance(42, 400);
        heartbeat(&reg);
        assert_eq!(read(&reg.lock().unwrap()).unwrap().done, 42, "heartbeat does not change progress");
        mark_failed(&reg, "deleting in iCloud: no network");
        let p = read(&reg.lock().unwrap()).unwrap();
        assert_eq!((p.phase, p.done, p.deleted, p.failed, p.bytes_done), (ReleasePhase::Failed, 42, 40, 2, 400));
        assert_eq!(p.error.as_deref(), Some("deleting in iCloud: no network"));
    }
}
