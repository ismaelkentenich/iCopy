//! When the next round is due. `None` = wait for a user command.
use crate::engine::{RoundEnd, RoundResult};
use std::time::Duration;

pub fn wait_after_round(r: &RoundResult, next_retry: Option<i64>, now: i64, interval_hours: u64) -> Option<Duration> {
    let interval = Duration::from_secs(interval_hours * 3600);
    match r.end {
        RoundEnd::Relist if r.verified > 0 => Some(Duration::ZERO),
        RoundEnd::Relist => Some(Duration::from_secs(60)),
        RoundEnd::SessionExpired | RoundEnd::Cancelled => None,
        RoundEnd::NoSpace | RoundEnd::DestMissing => Some(Duration::from_secs(600)),
        RoundEnd::Complete => match next_retry {
            Some(t) => Some(Duration::from_secs((t - now).max(5) as u64).min(interval)),
            None => Some(interval),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(end: RoundEnd, verified: usize) -> RoundResult {
        RoundResult { downloaded: 0, issues: Vec::new(), end, listed: 0, verified, failed: 0, deferred: 0 }
    }

    #[test]
    fn cases() {
        let s = Duration::from_secs;
        assert_eq!(wait_after_round(&r(RoundEnd::Relist, 3), None, 0, 4), Some(Duration::ZERO));
        assert_eq!(wait_after_round(&r(RoundEnd::Relist, 0), None, 0, 4), Some(s(60)));
        assert_eq!(wait_after_round(&r(RoundEnd::SessionExpired, 0), None, 0, 4), None);
        assert_eq!(wait_after_round(&r(RoundEnd::Cancelled, 0), None, 0, 4), None);
        assert_eq!(wait_after_round(&r(RoundEnd::NoSpace, 0), None, 0, 4), Some(s(600)));
        assert_eq!(wait_after_round(&r(RoundEnd::Complete, 0), None, 0, 4), Some(s(4 * 3600)));
        assert_eq!(wait_after_round(&r(RoundEnd::Complete, 0), Some(1030), 1000, 4), Some(s(30)));
        assert_eq!(wait_after_round(&r(RoundEnd::Complete, 0), Some(500), 1000, 4), Some(s(5)));
        assert_eq!(wait_after_round(&r(RoundEnd::Complete, 0), Some(100_000), 0, 4), Some(s(4 * 3600)));
    }
}
