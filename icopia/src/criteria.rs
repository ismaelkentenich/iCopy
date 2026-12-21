//! What gets freed from iCloud: keep the last N days (minimum 30) or choose capture years.
//! Selection is computed instantly over the local inventory (registry); the final one is
//! performed by `release::prepare` after re-listing iCloud and re-verifying on disk.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Nothing captured or added to iCloud in the last 30 days is ever freed.
pub const MIN_DAYS: u32 = 30;
/// "Keep the last..." presets: 30 days, 3, 6 and 12 months, 2 and 3 years.
pub const DAY_PRESETS: [u32; 6] = [30, 90, 180, 365, 730, 1095];
/// Target space presets in gigabytes (`1_000_000_000` bytes each, matching `bytes_dec`).
pub const TARGET_GB_PRESETS: [u64; 5] = [5, 10, 25, 50, 100];

/// Returns `true` if `ext` is a video container extension.
pub fn is_video_ext(ext: &str) -> bool {
    matches!(ext.trim().to_ascii_lowercase().as_str(), "mov" | "mp4" | "m4v" | "avi" | "3gp" | "mkv")
}

/// Optional media-kind filter when freeing space in iCloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ReleaseMedia {
    #[default]
    All,
    Videos,
    Photos,
}

impl ReleaseMedia {
    pub fn matches(self, is_video: bool) -> bool {
        match self {
            ReleaseMedia::All => true,
            ReleaseMedia::Videos => is_video,
            ReleaseMedia::Photos => !is_video,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Criteria {
    /// Keep the last N days in iCloud (at least `MIN_DAYS` is enforced).
    KeepDays(u32),
    /// Free only verified videos older than N days (at least `MIN_DAYS` is enforced).
    VideosOnly(u32),
    /// Free only verified photos older than N days (at least `MIN_DAYS` is enforced).
    PhotosOnly(u32),
    /// Free up to `bytes` of verified items (still keeping at least `MIN_DAYS`),
    /// picking largest files first (`largest_first = true`) or oldest items first (`false`).
    TargetBytes {
        bytes: u64,
        largest_first: bool,
        media: ReleaseMedia,
    },
    /// Free items captured in these years (never touching the last `MIN_DAYS` days).
    Years(BTreeSet<i32>),
    /// Free items captured in these `(year, month)` periods (never touching the last `MIN_DAYS` days).
    Months(BTreeSet<(i32, u8)>),
    /// Free everything EXCEPT items captured in these `(year, month)` periods (never touching the last `MIN_DAYS` days).
    ExcludeMonths(BTreeSet<(i32, u8)>),
    /// Free or keep `(year, month)` periods filtered by media kind (never touching the last `MIN_DAYS` days).
    PeriodMedia {
        months: BTreeSet<(i32, u8)>,
        keep: bool,
        media: ReleaseMedia,
    },
}

impl Criteria {
    /// Minimum days kept (never less than `MIN_DAYS`).
    pub fn days(&self) -> u32 {
        match self {
            Criteria::KeepDays(d) | Criteria::VideosOnly(d) | Criteria::PhotosOnly(d) => (*d).max(MIN_DAYS),
            Criteria::TargetBytes { .. }
            | Criteria::Years(_)
            | Criteria::Months(_)
            | Criteria::ExcludeMonths(_)
            | Criteria::PeriodMedia { .. } => MIN_DAYS,
        }
    }

    /// Cutoff (unix): only items captured and added before this are freed.
    pub fn cutoff(&self, now: i64) -> i64 {
        now - i64::from(self.days()) * 86_400
    }

    /// Chosen years (`None` = not a pure-year filter).
    pub fn years(&self) -> Option<&BTreeSet<i32>> {
        match self {
            Criteria::Years(a) => Some(a),
            _ => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Criteria::Years(a) => a.is_empty(),
            Criteria::Months(m) => m.is_empty(),
            Criteria::PeriodMedia { months, keep: false, .. } => months.is_empty(),
            Criteria::TargetBytes { bytes, .. } => *bytes == 0,
            Criteria::KeepDays(_)
            | Criteria::VideosOnly(_)
            | Criteria::PhotosOnly(_)
            | Criteria::ExcludeMonths(_)
            | Criteria::PeriodMedia { keep: true, .. } => false,
        }
    }
}

/// Parses a comma-separated list of years (`2026`), year ranges (`2023-2025`),
/// months (`2025-11`), or month ranges (`2025-01..2025-10`) into `(year, month)` pairs.
pub fn parse_periods(text: &str) -> Result<BTreeSet<(i32, u8)>, String> {
    let parse_year = |x: &str| {
        x.trim()
            .parse::<i32>()
            .ok()
            .filter(|a| (1900..=2200).contains(a))
            .ok_or_else(|| format!("invalid year: \"{x}\""))
    };
    let parse_ym = |x: &str| -> Result<(i32, u8), String> {
        let (y, m) = x.trim().split_once('-').ok_or_else(|| format!("invalid month: \"{x}\""))?;
        let y = parse_year(y)?;
        let m = m
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|m| (1..=12).contains(m))
            .ok_or_else(|| format!("invalid month: \"{x}\""))?;
        Ok((y, m))
    };
    let expand_ym_range = |a: (i32, u8), b: (i32, u8), chunk: &str| -> Result<Vec<(i32, u8)>, String> {
        if a > b {
            return Err(format!("reversed range: \"{chunk}\""));
        }
        let mut out = Vec::new();
        let (mut y, mut m) = a;
        while (y, m) <= b {
            out.push((y, m));
            if m == 12 {
                y += 1;
                m = 1;
            } else {
                m += 1;
            }
        }
        Ok(out)
    };
    let mut v = BTreeSet::new();
    for chunk in text.split(',').map(str::trim).filter(|x| !x.is_empty()) {
        if let Some((a, b)) = chunk.split_once("..") {
            let start = if a.trim().contains('-') { parse_ym(a)? } else { (parse_year(a)?, 1) };
            let end = if b.trim().contains('-') { parse_ym(b)? } else { (parse_year(b)?, 12) };
            v.extend(expand_ym_range(start, end, chunk)?);
        } else if let Some((a, b)) = chunk.split_once('-') {
            if b.trim().len() == 4 {
                let (ya, yb) = (parse_year(a)?, parse_year(b)?);
                v.extend(expand_ym_range((ya, 1), (yb, 12), chunk)?);
            } else {
                v.insert(parse_ym(chunk)?);
            }
        } else {
            let y = parse_year(chunk)?;
            for m in 1..=12 {
                v.insert((y, m));
            }
        }
    }
    if v.is_empty() {
        return Err("no periods specified".into());
    }
    Ok(v)
}

/// "2011-2019,2021,2023-2025" -> those years (hyphen ranges, inclusive).
pub fn parse_years(text: &str) -> Result<BTreeSet<i32>, String> {
    let mut v = BTreeSet::new();
    for chunk in text.split(',').map(str::trim).filter(|x| !x.is_empty()) {
        let num = |x: &str| x.trim().parse::<i32>().ok().filter(|a| (1900..=2200).contains(a)).ok_or_else(|| format!("invalid year: \"{x}\""));
        match chunk.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (num(a)?, num(b)?);
                if a > b {
                    return Err(format!("reversed range: \"{chunk}\""));
                }
                v.extend(a..=b);
            }
            None => {
                v.insert(num(chunk)?);
            }
        }
    }
    if v.is_empty() {
        return Err("no years specified".into());
    }
    Ok(v)
}

/// Formats a set of `(year, month)` periods into a compact, human-readable string
/// (e.g. `"2026, 2025-11, 2025-12"` when all 12 months of 2026 are selected).
pub fn format_periods(periods: &BTreeSet<(i32, u8)>) -> String {
    let mut by_year: std::collections::BTreeMap<i32, Vec<u8>> = Default::default();
    for &(y, m) in periods {
        by_year.entry(y).or_default().push(m);
    }
    let mut tokens = Vec::new();
    for (y, months) in by_year.into_iter().rev() {
        if months.len() == 12 {
            tokens.push(y.to_string());
        } else {
            for m in months.into_iter().rev() {
                tokens.push(format!("{y:04}-{m:02}"));
            }
        }
    }
    tokens.join(", ")
}

/// All capture years up to `year` inclusive (for `--until-year`).
pub fn until_year(year: i32) -> BTreeSet<i32> {
    (1900..=year).collect()
}

/// An iCloud item according to the registry (last listing, not yet deleted).
#[derive(Debug, Clone, PartialEq)]
pub struct InventoryRow {
    /// Capture year (local capture time, matching folders).
    pub year: i32,
    /// Capture month 1..=12 (local capture time, matching folders; 0 if unknown).
    pub month: u8,
    pub date_unix: i64,
    pub added_unix: Option<i64>,
    /// From the personal library (not Shared Photo Library).
    pub personal: bool,
    /// icopia knows how to copy everything it has in iCloud.
    pub releasable: bool,
    /// All its parts copied and verified.
    pub complete: bool,
    pub bytes: u64,
    /// Any part with atypical structure confirmed by double download.
    pub atypical: bool,
    /// `true` if the asset's original media is a video (mov/mp4/m4v/avi/3gp/mkv).
    pub is_video: bool,
}

impl InventoryRow {
    fn recent(&self, cutoff: i64) -> bool {
        self.date_unix.max(self.added_unix.unwrap_or(self.date_unix)) >= cutoff
    }
}

/// Result of applying criteria to the inventory.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selection {
    pub items: u64,
    pub bytes: u64,
    pub photos: u64,
    pub photo_bytes: u64,
    pub videos: u64,
    pub video_bytes: u64,
    /// Capture date of oldest and newest selected items (unix).
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// In chosen range but excluded, by reason (each item counts toward the first applicable).
    pub shared: u64,
    pub non_releasable: u64,
    pub not_copied: u64,
    pub recent: u64,
    /// Of the selected ones, those with confirmed atypical structure (still freed).
    pub atypical: u64,
}

/// Why an item in the chosen range is not freed (`None` = freed).
fn exclusion(f: &InventoryRow, cutoff: i64) -> Option<fn(&mut Selection) -> &mut u64> {
    if !f.personal {
        Some(|s| &mut s.shared)
    } else if !f.releasable {
        Some(|s| &mut s.non_releasable)
    } else if !f.complete {
        Some(|s| &mut s.not_copied)
    } else if f.recent(cutoff) {
        Some(|s| &mut s.recent)
    } else {
        None
    }
}

/// Applies criteria. Range is by capture date (before cutoff, or in chosen years);
/// within it, shared, non-releasable, uncopied, and recently added items are excluded.
pub fn select(inventory: &[InventoryRow], c: &Criteria, now: i64) -> Selection {
    let cutoff = c.cutoff(now);
    let mut s = Selection::default();
    let mut eligible: Vec<&InventoryRow> = Vec::new();
    for f in inventory {
        let in_range = match c {
            Criteria::Years(a) => a.contains(&f.year),
            Criteria::Months(m) => m.contains(&(f.year, f.month)),
            Criteria::ExcludeMonths(keep) => f.date_unix < cutoff && !keep.contains(&(f.year, f.month)),
            Criteria::PeriodMedia { months, keep, media } => {
                media.matches(f.is_video)
                    && if *keep {
                        f.date_unix < cutoff && !months.contains(&(f.year, f.month))
                    } else {
                        months.contains(&(f.year, f.month))
                    }
            }
            Criteria::VideosOnly(_) => f.date_unix < cutoff && f.is_video,
            Criteria::PhotosOnly(_) => f.date_unix < cutoff && !f.is_video,
            Criteria::KeepDays(_) => f.date_unix < cutoff,
            Criteria::TargetBytes { media, .. } => f.date_unix < cutoff && media.matches(f.is_video),
        };
        if !in_range {
            continue;
        }
        match exclusion(f, cutoff) {
            Some(field) => *field(&mut s) += 1,
            None => eligible.push(f),
        }
    }
    if let Criteria::TargetBytes { bytes: target, largest_first, .. } = c {
        if *target == 0 {
            return s;
        }
        if *largest_first {
            eligible.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.date_unix.cmp(&b.date_unix)));
        } else {
            eligible.sort_by(|a, b| a.date_unix.cmp(&b.date_unix).then_with(|| b.bytes.cmp(&a.bytes)));
        }
        for f in eligible {
            if s.bytes >= *target {
                break;
            }
            add_selected(&mut s, f);
        }
    } else {
        for f in eligible {
            add_selected(&mut s, f);
        }
    }
    s
}

fn add_selected(s: &mut Selection, f: &InventoryRow) {
    s.items += 1;
    s.bytes += f.bytes;
    if f.is_video {
        s.videos += 1;
        s.video_bytes += f.bytes;
    } else {
        s.photos += 1;
        s.photo_bytes += f.bytes;
    }
    s.atypical += u64::from(f.atypical);
    s.from = Some(s.from.map_or(f.date_unix, |d| d.min(f.date_unix)));
    s.to = Some(s.to.map_or(f.date_unix, |h| h.max(f.date_unix)));
}

/// Releasable summary per capture year (for "by years" checkboxes), newest to oldest.
#[derive(Debug, Clone, PartialEq)]
pub struct YearSummary {
    pub year: i32,
    pub items: u64,
    pub bytes: u64,
    /// Total items from that year in iCloud (including those that would not be freed).
    pub in_icloud: u64,
}

pub fn by_years(inventory: &[InventoryRow], now: i64) -> Vec<YearSummary> {
    let cutoff = now - i64::from(MIN_DAYS) * 86_400;
    let mut map: std::collections::BTreeMap<i32, YearSummary> = Default::default();
    for f in inventory {
        let a = map.entry(f.year).or_insert(YearSummary { year: f.year, items: 0, bytes: 0, in_icloud: 0 });
        a.in_icloud += 1;
        if exclusion(f, cutoff).is_none() {
            a.items += 1;
            a.bytes += f.bytes;
        }
    }
    map.into_values().rev().collect()
}

/// Releasable summary per capture month `(year, month)` for a given year (months 1..=12).
#[derive(Debug, Clone, PartialEq)]
pub struct MonthSummary {
    pub year: i32,
    pub month: u8,
    pub items: u64,
    pub bytes: u64,
    pub in_icloud: u64,
}

pub fn by_months_for_year(inventory: &[InventoryRow], year: i32, now: i64) -> [MonthSummary; 12] {
    let cutoff = now - i64::from(MIN_DAYS) * 86_400;
    let mut out = std::array::from_fn(|i| MonthSummary {
        year,
        month: (i + 1) as u8,
        items: 0,
        bytes: 0,
        in_icloud: 0,
    });
    for f in inventory {
        if f.year == year && (1..=12).contains(&f.month) {
            let slot = &mut out[(f.month - 1) as usize];
            slot.in_icloud += 1;
            if exclusion(f, cutoff).is_none() {
                slot.items += 1;
                slot.bytes += f.bytes;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;
    const NOW: i64 = 2_000_000_000;

    fn row(year: i32, days_ago: i64) -> InventoryRow {
        row_ym(year, 6, days_ago)
    }

    fn row_ym(year: i32, month: u8, days_ago: i64) -> InventoryRow {
        InventoryRow {
            year,
            month,
            date_unix: NOW - days_ago * DAY,
            added_unix: None,
            personal: true,
            releasable: true,
            complete: true,
            bytes: 10,
            atypical: false,
            is_video: false,
        }
    }

    #[test]
    fn years_in_text_with_ranges() {
        assert_eq!(parse_years("2011-2013, 2021,2023-2024").unwrap().into_iter().collect::<Vec<_>>(), vec![2011, 2012, 2013, 2021, 2023, 2024]);
        assert!(parse_years("2019-2011").is_err());
        assert!(parse_years("abc").is_err());
        assert!(parse_years(" , ").is_err());
        let h = until_year(2025);
        assert!(h.contains(&1990) && h.contains(&2025) && !h.contains(&2026));
        // Exact cutoff by local capture year: Dec 31 2025 enters, Jan 1 2026 does not.
        let mut last = row(2025, 400);
        last.date_unix = NOW - 300 * DAY;
        let first = row(2026, 299);
        let s = select(&[last, first], &Criteria::Years(h), NOW);
        assert_eq!(s.items, 1);
    }

    #[test]
    fn keep_days_respects_minimum_of_30() {
        assert_eq!(Criteria::KeepDays(7).days(), 30);
        assert_eq!(Criteria::KeepDays(365).days(), 365);
        assert_eq!(Criteria::Years(BTreeSet::new()).days(), 30);
        let inv = [row(2026, 10), row(2026, 40), row(2025, 400)];
        let s = select(&inv, &Criteria::KeepDays(0), NOW);
        assert_eq!((s.items, s.bytes), (2, 20), "10 days ago is never included");
        let s = select(&inv, &Criteria::KeepDays(365), NOW);
        assert_eq!(s.items, 1);
        assert_eq!((s.from, s.to), (Some(NOW - 400 * DAY), Some(NOW - 400 * DAY)));
    }

    #[test]
    fn exclusions_with_reason() {
        let mut shared = row(2020, 2000);
        shared.personal = false;
        let mut weird = row(2020, 2000);
        weird.releasable = false;
        let mut uncopied = row(2020, 2000);
        uncopied.complete = false;
        let mut added = row(2020, 2000);
        added.added_unix = Some(NOW - 5 * DAY);
        let mut atypical = row(2020, 2000);
        atypical.atypical = true;
        let inv = [shared, weird, uncopied, added, atypical, row(2019, 2500)];
        let s = select(&inv, &Criteria::KeepDays(30), NOW);
        assert_eq!((s.items, s.shared, s.non_releasable, s.not_copied, s.recent, s.atypical), (2, 1, 1, 1, 1, 1));
        assert_eq!(s.from, Some(NOW - 2500 * DAY));
        // Recently added: kept even if photo is old, including with "keep 30 days".
        let s = select(&inv, &Criteria::KeepDays(3 * 365), NOW);
        assert_eq!((s.items, s.recent), (2, 1));
    }

    #[test]
    fn by_years_picks_only_those_and_never_recent() {
        let inv = [row(2026, 5), row(2026, 60), row(2024, 700), row(2023, 1100), row(2023, 1150)];
        let years = |v: &[i32]| Criteria::Years(v.iter().copied().collect());
        let s = select(&inv, &years(&[2023]), NOW);
        assert_eq!((s.items, s.bytes), (2, 20));
        let s = select(&inv, &years(&[2026]), NOW);
        assert_eq!((s.items, s.recent), (1, 1), "5 days ago is kept");
        let empty = years(&[]);
        assert!(empty.is_empty());
        assert_eq!(select(&inv, &empty, NOW).items, 0);
        let rows = by_years(&inv, NOW);
        assert_eq!(rows.iter().map(|a| (a.year, a.items, a.in_icloud)).collect::<Vec<_>>(), vec![(2026, 1, 2), (2024, 1, 1), (2023, 2, 2)]);
    }

    #[test]
    fn keep_and_delete_specific_months_and_years() {
        let periods = parse_periods("2026, 2025-11, 2025-12").unwrap();
        assert!(periods.contains(&(2026, 1)) && periods.contains(&(2026, 12)));
        assert!(periods.contains(&(2025, 11)) && periods.contains(&(2025, 12)));
        assert!(!periods.contains(&(2025, 10)));

        let range = parse_periods("2025-01..2025-03").unwrap();
        assert_eq!(range.into_iter().collect::<Vec<_>>(), vec![(2025, 1), (2025, 2), (2025, 3)]);

        let inv = [
            row_ym(2026, 12, 5),   // last 30 days: never deleted
            row_ym(2026, 3, 250),  // kept by 2026
            row_ym(2025, 12, 370), // kept by 2025-12
            row_ym(2025, 11, 400), // kept by 2025-11
            row_ym(2025, 10, 430), // freed!
            row_ym(2024, 5, 900),  // freed!
        ];
        let keep = select(&inv, &Criteria::ExcludeMonths(periods.clone()), NOW);
        assert_eq!((keep.items, keep.bytes), (2, 20), "only Oct 2025 and May 2024 are freed");

        // Deleting specifically 2025-11 and 2026-12 still protects the 5-day-old item!
        let del = select(&inv, &Criteria::Months(periods.clone()), NOW);
        assert_eq!((del.items, del.recent), (3, 1), "3 older items in 2026/Nov-Dec 2025 freed; 5-day-old protected");

        // Round-trip formatting compacts full years and keeps individual months.
        let formatted = format_periods(&periods);
        assert_eq!(formatted, "2026, 2025-12, 2025-11");
        assert_eq!(parse_periods(&formatted).unwrap(), periods);
    }

    #[test]
    fn videos_only_criteria_and_breakdown() {
        let mut v_old = row_ym(2024, 5, 400);
        v_old.is_video = true;
        v_old.bytes = 500;
        let mut v_recent = row_ym(2026, 12, 5);
        v_recent.is_video = true;
        v_recent.bytes = 900;
        let p_old = row_ym(2024, 5, 400);
        let inv = [v_old, v_recent, p_old];

        let all = select(&inv, &Criteria::KeepDays(30), NOW);
        assert_eq!((all.photos, all.photo_bytes, all.videos, all.video_bytes), (1, 10, 1, 500));

        let vids = select(&inv, &Criteria::VideosOnly(0), NOW);
        assert_eq!((vids.items, vids.bytes, vids.videos, vids.photos), (1, 500, 1, 0), "only old video freed; recent video protected");

        let photos = select(&inv, &Criteria::PhotosOnly(0), NOW);
        assert_eq!((photos.items, photos.bytes, photos.videos, photos.photos), (1, 10, 0, 1), "only old photo freed");
    }

    #[test]
    fn target_bytes_oldest_and_largest_first_respect_safety() {
        let mut old_small = row_ym(2020, 1, 2000);
        old_small.bytes = 100;
        let mut mid_huge_video = row_ym(2023, 6, 900);
        mid_huge_video.bytes = 800;
        mid_huge_video.is_video = true;
        let mut newer_med = row_ym(2025, 3, 300);
        newer_med.bytes = 300;
        let mut recent_giant = row_ym(2026, 12, 5);
        recent_giant.bytes = 5_000;
        recent_giant.is_video = true;
        let mut old_added_recently = row_ym(2019, 4, 2500);
        old_added_recently.bytes = 4_000;
        old_added_recently.added_unix = Some(NOW - 5 * DAY);
        let inv = [newer_med, old_small, mid_huge_video, recent_giant, old_added_recently];

        // Largest first aiming for 750 bytes -> picks mid_huge_video (800 bytes), never recent_giant or old_added_recently.
        let s_lg = select(
            &inv,
            &Criteria::TargetBytes { bytes: 750, largest_first: true, media: ReleaseMedia::All },
            NOW,
        );
        assert_eq!((s_lg.items, s_lg.bytes, s_lg.videos, s_lg.recent), (1, 800, 1, 1));

        // Oldest first aiming for 750 bytes -> picks old_small (100) + mid_huge_video (800) = 900 bytes.
        let s_old = select(
            &inv,
            &Criteria::TargetBytes { bytes: 750, largest_first: false, media: ReleaseMedia::All },
            NOW,
        );
        assert_eq!((s_old.items, s_old.bytes), (2, 900));

        // Photos only target -> ignores videos completely.
        let s_ph = select(
            &inv,
            &Criteria::TargetBytes { bytes: 1_000, largest_first: true, media: ReleaseMedia::Photos },
            NOW,
        );
        assert_eq!((s_ph.items, s_ph.bytes, s_ph.photos, s_ph.videos), (2, 400, 2, 0));
    }
}
