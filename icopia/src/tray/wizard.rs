//! "Free up iCloud space" wizard (no drawing): steps, selection, controls,
//! screen layout, keyboard navigation, and the press-and-hold button. Drawn by `wizard_gdi`
//! and hosted by the tray (`wizard_window`), which runs the work on the engine thread.
use crate::criteria::{self, Criteria, InventoryRow, ReleaseMedia, Selection, YearSummary, DAY_PRESETS, TARGET_GB_PRESETS};
use crate::i18n::{t, T};
use crate::release_progress::ReleaseProgress;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Window client area size at 96 dpi.
/// Size the content was designed for; in a smaller window it is drawn smaller.
pub const WIDTH: i32 = 620;
pub const HEIGHT: i32 = 700;
const MAX_WIDTH: i32 = 860;
pub const M: i32 = 28;
pub const CONTENT_Y: i32 = 114;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Choose,
    Review,
    Confirm,
    Running,
    Result,
}

impl Step {
    pub const ALL: [Step; 5] = [Step::Choose, Step::Review, Step::Confirm, Step::Running, Step::Result];

    pub fn name(self) -> &'static str {
        t(match self {
            Step::Choose => T::AsPaso1,
            Step::Review => T::AsPaso2,
            Step::Confirm => T::AsPaso3,
            Step::Running => T::AsPaso4,
            Step::Result => T::AsPaso5,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Days,
    Target,
    Years,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PeriodAction {
    /// Delete only the selected years/months (still keeping the last 30 days).
    #[default]
    Delete,
    /// Keep the selected years/months and delete everything else (still keeping the last 30 days).
    Keep,
}

/// Output of the review (listing + re-verification) on the engine.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlanSummary {
    pub items: u64,
    pub bytes: u64,
    pub photos: u64,
    pub photo_bytes: u64,
    pub videos: u64,
    pub video_bytes: u64,
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// Candidates re-verified on disk (ready plus excluded).
    pub reverified: u64,
    pub excluded_reverification: u64,
    pub unverified: u64,
    pub non_releasable: u64,
    pub atypical: u64,
    /// Left out because the second copy does not have them yet.
    pub no_second_copy: u64,
    pub kept_hidden: u64,
    /// Everything proposed is verified in two places.
    pub second_copy: bool,
    /// `.icopia\plan_liberar.csv`
    pub list: Option<PathBuf>,
    /// Largest capture years in this plan: `(year, items, bytes)`, sorted by bytes descending.
    pub top_years: Vec<(i32, u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FinalSummary {
    pub deleted: u64,
    pub bytes: u64,
    pub failed: u64,
    pub cancelled: bool,
    pub session: String,
    /// `.icopia\borrados.csv`
    pub csv: Option<PathBuf>,
}

/// Events sent by the engine to the wizard.
#[derive(Debug, Clone, PartialEq)]
pub enum ReleaseEvent {
    Plan(PlanSummary),
    ReviewFailed(String),
    /// The plan was not confirmed in time (or no longer exists): it must be reviewed again.
    PlanExpired,
    Finished(FinalSummary),
    Failed(String),
    Restored { restored: u64, failed: u64 },
    RestoreFailed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReviewState {
    InProgress,
    Ready(PlanSummary),
    /// Not confirmed in time: nothing was deleted.
    Expired,
    Error(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RestoreState {
    None,
    /// First click: asks for a second click to confirm.
    Confirm,
    InProgress,
    Done { restored: u64, failed: u64 },
    Error(String),
}

/// Actions requested by the wizard from the tray.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Review(Criteria),
    CancelReview,
    /// Go back to choosing or close without deleting: the engine discards the plan.
    Discard,
    Execute,
    Pause(bool),
    CancelDelete,
    OpenFile(PathBuf),
    /// Show in the gallery the photos of this plan (CSV).
    ShowPhotos(PathBuf),
    OpenUrl(String),
    OpenFolder,
    HideToTray,
    Restore(String),
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    DaysMode,
    Preset(usize),
    TargetMode,
    TargetPreset(usize),
    TargetOrderOldest,
    TargetOrderLargest,
    YearsMode,
    SelectAllPeriods,
    ClearPeriods,
    PeriodActionDelete,
    PeriodActionKeep,
    Year(i32),
    ExpandYear(i32),
    BackToYears,
    ToggleWholeYear(i32),
    Month(i32, u8),
    MediaFilter(ReleaseMedia),
    ViewPhotos,
    ViewList,
    OpenFolder,
    Understood,
    Hold,
    HideToTray,
    ViewDeleted,
    Restore,
    OpenIcloudPhotos,
    /// Footer buttons.
    Secondary,
    Primary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x as f64 && x < (self.x + self.w) as f64 && y >= self.y as f64 && y < (self.y + self.h) as f64
    }
}

/// Press-and-hold button: fires after `DURATION` without releasing; releasing early cancels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HoldButton {
    since: Option<f64>,
    done: bool,
}

impl HoldButton {
    pub const DURATION: f64 = 2.0;

    pub fn press(&mut self, t: f64) {
        if !self.done && self.since.is_none() {
            self.since = Some(t);
        }
    }

    pub fn release(&mut self) {
        if !self.done {
            self.since = None;
        }
    }

    pub fn is_pressed(&self) -> bool {
        self.since.is_some() && !self.done
    }

    /// 0–1: how full the hold bar is.
    pub fn progress(&self, t: f64) -> f64 {
        if self.done {
            return 1.0;
        }
        self.since.map(|d| ((t - d) / Self::DURATION).clamp(0.0, 1.0)).unwrap_or(0.0)
    }

    /// `true` once, when completed.
    pub fn tick(&mut self, t: f64) -> bool {
        if !self.done && self.since.is_some_and(|d| t - d >= Self::DURATION) {
            self.done = true;
            return true;
        }
        false
    }

    pub fn reset(&mut self) {
        *self = HoldButton::default();
    }
}

pub struct Wizard {
    /// Size of the window (96 dpi pixels).
    pub size: (i32, i32),
    pub step: Step,
    pub mode: Mode,
    pub media: ReleaseMedia,
    pub period_action: PeriodAction,
    pub preset: usize,
    pub target_preset: usize,
    pub target_custom_gb: Option<u64>,
    pub target_largest_first: bool,
    pub chosen_years: BTreeSet<i32>,
    pub chosen_months: BTreeSet<(i32, u8)>,
    /// When `Some(year)`, shows the 12-month picker for that year.
    pub expanded_year: Option<i32>,
    pub inventory: Vec<InventoryRow>,
    pub years: Vec<YearSummary>,
    pub now: i64,
    selection: Selection,
    pub review: ReviewState,
    pub understood: bool,
    pub hold: HoldButton,
    pub paused: bool,
    pub cancelling: bool,
    pub result: Option<FinalSummary>,
    pub restore: RestoreState,
    /// Progress read from the registry (written by the engine).
    pub progress: Option<ReleaseProgress>,
    pub focus: Option<Control>,
    pub hover: Option<Control>,
    /// Hovered completed step circle in the top step bar (`y < CONTENT_Y`).
    pub hover_step: Option<Step>,
    /// Control pressed by mouse (click counts on release over the same control).
    pub pressed: Option<Control>,
}

impl Wizard {
    pub fn new(inventory: Vec<InventoryRow>, now: i64) -> Wizard {
        let years = criteria::by_years(&inventory, now);
        let mut a = Wizard {
            size: (WIDTH, HEIGHT),
            step: Step::Choose,
            mode: Mode::Days,
            media: ReleaseMedia::All,
            period_action: PeriodAction::Delete,
            preset: 0,
            target_preset: 1, // 10 GB default
            target_custom_gb: None,
            target_largest_first: true,
            chosen_years: BTreeSet::new(),
            chosen_months: BTreeSet::new(),
            expanded_year: None,
            inventory,
            years,
            now,
            selection: Selection::default(),
            review: ReviewState::InProgress,
            understood: false,
            hold: HoldButton::default(),
            paused: false,
            cancelling: false,
            result: None,
            restore: RestoreState::None,
            progress: None,
            focus: None,
            hover: None,
            hover_step: None,
            pressed: None,
        };
        a.recalculate();
        a
    }

    /// Starts over with a fresh inventory (when reopening the wizard).
    pub fn reset(&mut self, inventory: Vec<InventoryRow>, now: i64) {
        let (mode, media, period_action, preset, target_preset, target_custom_gb, target_largest_first, months) = (
            self.mode,
            self.media,
            self.period_action,
            self.preset,
            self.target_preset,
            self.target_custom_gb,
            self.target_largest_first,
            std::mem::take(&mut self.chosen_months),
        );
        let size = self.size;
        *self = Wizard::new(inventory, now);
        self.size = size;
        self.mode = mode;
        self.media = media;
        self.period_action = period_action;
        self.preset = preset;
        self.target_preset = target_preset;
        self.target_custom_gb = target_custom_gb;
        self.target_largest_first = target_largest_first;
        self.chosen_months = months.into_iter().filter(|(y, _)| self.years.iter().any(|x| x.year == *y)).collect();
        self.sync_chosen_years();
        self.recalculate();
    }

    fn sync_chosen_years(&mut self) {
        self.chosen_years.clear();
        for y in &self.years {
            if (1..=12).all(|m| self.chosen_months.contains(&(y.year, m))) {
                self.chosen_years.insert(y.year);
            }
        }
    }

    /// How many months (0..=12) are selected for `year`.
    pub fn selected_months_in_year(&self, year: i32) -> usize {
        (1..=12).filter(|&m| self.chosen_months.contains(&(year, m))).count()
    }

    /// Pre-selects a mode/criteria before showing the wizard (e.g. from the Free up tab).
    pub fn apply_preset(&mut self, mode: Mode, preset: usize, months: Option<BTreeSet<(i32, u8)>>, media: ReleaseMedia) {
        if self.busy() || self.step != Step::Choose {
            return;
        }
        self.mode = mode;
        self.media = media;
        self.preset = preset.min(DAY_PRESETS.len() - 1);
        self.expanded_year = None;
        if let Some(m) = months {
            self.period_action = PeriodAction::Delete;
            self.chosen_months = m;
            self.sync_chosen_years();
        }
        self.recalculate();
    }

    /// Pre-selects the target-GB mode (e.g. from a quick space-goal chip on the Free up tab).
    pub fn apply_target_gb(&mut self, gb: u64, largest_first: bool) {
        if self.busy() || self.step != Step::Choose {
            return;
        }
        self.mode = Mode::Target;
        self.media = ReleaseMedia::All;
        self.target_largest_first = largest_first;
        if let Some(idx) = TARGET_GB_PRESETS.iter().position(|&g| g == gb) {
            self.target_preset = idx;
            self.target_custom_gb = None;
        } else {
            self.target_custom_gb = Some(gb);
        }
        self.expanded_year = None;
        self.recalculate();
    }

    pub fn active_target_gb(&self) -> u64 {
        self.target_custom_gb.unwrap_or_else(|| TARGET_GB_PRESETS[self.target_preset.min(TARGET_GB_PRESETS.len() - 1)])
    }

    pub fn criteria(&self) -> Criteria {
        match self.mode {
            Mode::Days => {
                let d = DAY_PRESETS[self.preset];
                match self.media {
                    ReleaseMedia::All => Criteria::KeepDays(d),
                    ReleaseMedia::Videos => Criteria::VideosOnly(d),
                    ReleaseMedia::Photos => Criteria::PhotosOnly(d),
                }
            }
            Mode::Target => Criteria::TargetBytes {
                bytes: self.active_target_gb().saturating_mul(1_000_000_000),
                largest_first: self.target_largest_first,
                media: self.media,
            },
            Mode::Years => {
                if self.media != ReleaseMedia::All {
                    return Criteria::PeriodMedia {
                        months: self.chosen_months.clone(),
                        keep: self.period_action == PeriodAction::Keep,
                        media: self.media,
                    };
                }
                match self.period_action {
                    PeriodAction::Keep => Criteria::ExcludeMonths(self.chosen_months.clone()),
                    PeriodAction::Delete => {
                        let only_full_years = self.chosen_months.iter().all(|(y, _)| self.chosen_years.contains(y));
                        if only_full_years {
                            Criteria::Years(self.chosen_years.clone())
                        } else {
                            Criteria::Months(self.chosen_months.clone())
                        }
                    }
                }
            }
        }
    }

    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    fn recalculate(&mut self) {
        self.selection = criteria::select(&self.inventory, &self.criteria(), self.now);
    }

    /// Is a deletion running (cannot be abandoned)?
    pub fn busy(&self) -> bool {
        self.step == Step::Running
    }

    // ---- Layout (96 dpi) ----

    /// The content is a centered column that widens with the window up to `MAX_WIDTH`.
    fn column(&self) -> i32 {
        self.size.0.clamp(WIDTH, MAX_WIDTH)
    }

    pub fn left(&self) -> i32 {
        (self.size.0 - self.column()).max(0) / 2 + M
    }

    fn right(&self) -> i32 {
        self.left() + self.inner()
    }

    /// Width of the column without its margins.
    pub fn inner(&self) -> i32 {
        self.column() - 2 * M
    }

    /// The footer stays at the bottom of the window.
    fn footer_y(&self) -> i32 {
        self.size.1.max(HEIGHT) - 64
    }

    /// Completed step circle under `(x, y)` in the top step header (`y` around `64`), if navigable back.
    pub fn step_nav_at(&self, x: f64, y: f64) -> Option<Step> {
        if !(56.0..=92.0).contains(&y) || matches!(self.step, Step::Choose | Step::Running | Step::Result) {
            return None;
        }
        if self.step == Step::Review && self.review == ReviewState::InProgress {
            return None;
        }
        let usable = self.inner() as f64;
        let seg = usable / Step::ALL.len() as f64;
        for (i, &st) in Step::ALL.iter().enumerate() {
            if st < self.step {
                let x0 = self.left() as f64 + i as f64 * seg;
                if x >= x0 && x < x0 + seg {
                    return Some(st);
                }
            }
        }
        None
    }

    pub fn navigate_back_to(&mut self, target: Step) -> Option<Action> {
        match (self.step, target) {
            (Step::Confirm, Step::Review) => {
                self.step = Step::Review;
                self.focus = Some(Control::Primary);
                None
            }
            (Step::Confirm | Step::Review, Step::Choose) if self.review != ReviewState::InProgress => {
                self.step = Step::Choose;
                self.focus = Some(Control::Primary);
                Some(Action::Discard)
            }
            _ => None,
        }
    }

    /// Columns in the year grid: 3, or more if there are many years (at most 5 rows).
    fn year_columns(&self) -> i32 {
        ((self.years.len() as i32 + 4) / 5).clamp(3, 5)
    }

    pub fn media_filter_rect(&self, media: ReleaseMedia) -> Rect {
        let i = match media {
            ReleaseMedia::All => 0,
            ReleaseMedia::Videos => 1,
            ReleaseMedia::Photos => 2,
        };
        let (w, gap) = (66, 3);
        let x0 = self.right() - (3 * w + 2 * gap);
        Rect::new(x0 + i * (w + gap), 118, w, 26)
    }

    pub fn days_mode_rect(&self) -> Rect {
        if self.mode == Mode::Days {
            Rect::new(self.left(), 160, self.inner(), 38)
        } else {
            Rect::new(self.left(), 158, self.inner(), 42)
        }
    }

    pub fn year_rect(&self, i: usize) -> Rect {
        let cols = self.year_columns();
        let width = self.inner() - 22;
        let w = (width - 8 * (cols - 1)) / cols;
        let (r, c) = (i as i32 / cols, i as i32 % cols);
        Rect::new(self.left() + 22 + c * (w + 8), 316 + r * 36, w, 33)
    }

    pub fn year_check_rect(&self, i: usize) -> Rect {
        let r = self.year_rect(i);
        Rect::new(r.x, r.y, r.w - 22, r.h)
    }

    pub fn year_expand_rect(&self, i: usize) -> Rect {
        let r = self.year_rect(i);
        Rect::new(r.x + r.w - 22, r.y, 22, r.h)
    }

    pub fn month_rect(&self, month: u8) -> Rect {
        let idx = (month.saturating_sub(1)) as i32;
        let cols = 4;
        let width = self.inner() - 22;
        let w = (width - 8 * (cols - 1)) / cols;
        let (r, c) = (idx / cols, idx % cols);
        Rect::new(self.left() + 22 + c * (w + 8), 350 + r * 46, w, 40)
    }

    pub fn preset_rect(&self, i: usize) -> Rect {
        let w = 80;
        Rect::new(self.left() + 22 + i as i32 * (w + 8), 204, w, 28)
    }

    pub fn target_mode_rect(&self) -> Rect {
        if self.mode == Mode::Target {
            Rect::new(self.left(), 214, self.inner() - 168, 38)
        } else {
            let y = if self.mode == Mode::Days { 250 } else { 212 };
            Rect::new(self.left(), y, self.inner(), 42)
        }
    }

    pub fn target_order_rect(&self, largest: bool) -> Rect {
        let x = if largest { self.right() - 78 } else { self.right() - 160 };
        Rect::new(x, 218, 78, 26)
    }

    pub fn target_preset_rect(&self, i: usize) -> Rect {
        let w = 88;
        Rect::new(self.left() + 22 + i as i32 * (w + 8), 258, w, 28)
    }

    /// Footer buttons: (secondary, primary).
    pub fn footer_rect(&self, c: Control) -> Rect {
        let (w, h, y) = (132, 34, self.footer_y() + 15);
        match c {
            Control::Primary => Rect::new(self.right() - w, y, w, h),
            _ => Rect::new(self.right() - 2 * w - 8, y, w, h),
        }
    }

    /// "By years and months": positioned cleanly below `DaysMode` and `TargetMode`.
    pub fn years_mode_rect(&self) -> Rect {
        match self.mode {
            Mode::Days | Mode::Target => Rect::new(self.left(), 304, self.inner(), 42),
            Mode::Years => Rect::new(self.left(), 268, self.inner() - 296, 26),
        }
    }

    pub fn select_all_periods_rect(&self) -> Rect {
        Rect::new(self.right() - 290, 268, 62, 26)
    }

    pub fn clear_periods_rect(&self) -> Rect {
        Rect::new(self.right() - 224, 268, 66, 26)
    }

    pub fn period_action_rect(&self, keep: bool) -> Rect {
        let x = if keep { self.right() - 74 } else { self.right() - 152 };
        Rect::new(x, 268, 74, 26)
    }

    pub fn hold_rect(&self) -> Rect {
        Rect::new(self.left(), 394, self.inner(), 58)
    }

    /// Visible controls for the current step, in tab order, with their rectangles.
    pub fn controls(&self) -> Vec<(Control, Rect)> {
        let mut v = Vec::new();
        match self.step {
            Step::Choose => {
                v.push((Control::DaysMode, self.days_mode_rect()));
                if self.mode == Mode::Days {
                    for i in 0..DAY_PRESETS.len() {
                        v.push((Control::Preset(i), self.preset_rect(i)));
                    }
                }
                v.push((Control::TargetMode, self.target_mode_rect()));
                if self.mode == Mode::Target {
                    for i in 0..TARGET_GB_PRESETS.len() {
                        v.push((Control::TargetPreset(i), self.target_preset_rect(i)));
                    }
                    v.push((Control::TargetOrderOldest, self.target_order_rect(false)));
                    v.push((Control::TargetOrderLargest, self.target_order_rect(true)));
                }
                v.push((Control::YearsMode, self.years_mode_rect()));
                if self.mode == Mode::Years {
                    if let Some(y) = self.expanded_year {
                        v.push((Control::BackToYears, Rect::new(self.left() + 22, 316, 116, 28)));
                        v.push((Control::ToggleWholeYear(y), Rect::new(self.right() - 120, 316, 120, 28)));
                        for m in 1..=12u8 {
                            v.push((Control::Month(y, m), self.month_rect(m)));
                        }
                    } else {
                        for (i, a) in self.years.iter().enumerate() {
                            v.push((Control::Year(a.year), self.year_check_rect(i)));
                            v.push((Control::ExpandYear(a.year), self.year_expand_rect(i)));
                        }
                    }
                    v.push((Control::SelectAllPeriods, self.select_all_periods_rect()));
                    v.push((Control::ClearPeriods, self.clear_periods_rect()));
                    v.push((Control::PeriodActionDelete, self.period_action_rect(false)));
                    v.push((Control::PeriodActionKeep, self.period_action_rect(true)));
                }
                for media in [ReleaseMedia::All, ReleaseMedia::Videos, ReleaseMedia::Photos] {
                    v.push((Control::MediaFilter(media), self.media_filter_rect(media)));
                }
            }
            Step::Review => {
                if let ReviewState::Ready(r) = &self.review {
                    if r.list.is_some() && r.items > 0 {
                        v.push((Control::ViewPhotos, Rect::new(self.left(), 572, 152, 34)));
                        v.push((Control::ViewList, Rect::new(self.left() + 162, 572, 152, 34)));
                        v.push((Control::OpenFolder, Rect::new(self.left() + 324, 572, 152, 34)));
                    }
                }
            }
            Step::Confirm => {
                v.push((Control::Understood, Rect::new(self.left(), 322, self.inner(), 54)));
                v.push((Control::Hold, self.hold_rect()));
            }
            Step::Running => {
                v.push((Control::HideToTray, Rect::new(self.left(), self.footer_y() + 15, 184, 34)));
            }
            Step::Result => {
                if self.result.as_ref().is_some_and(|r| r.csv.is_some()) {
                    v.push((Control::ViewDeleted, Rect::new(self.left(), 334, 172, 34)));
                }
                if self.result.as_ref().is_some_and(|r| r.deleted > 0) {
                    v.push((Control::OpenIcloudPhotos, Rect::new(self.left() + 182, 334, 172, 34)));
                }
                if self.result.as_ref().is_some_and(|r| r.deleted > 0) && !matches!(self.restore, RestoreState::Done { .. }) {
                    v.push((Control::Restore, Rect::new(self.left() + 364, 334, 200, 34)));
                }
            }
        }
        if self.footer_text(Control::Secondary).is_some() {
            v.push((Control::Secondary, self.footer_rect(Control::Secondary)));
        }
        if self.footer_text(Control::Primary).is_some() {
            v.push((Control::Primary, self.footer_rect(Control::Primary)));
        }
        v
    }

    pub fn control_at(&self, x: f64, y: f64) -> Option<Control> {
        self.controls().into_iter().find(|(_, r)| r.contains(x, y)).map(|(c, _)| c)
    }

    /// Label of the footer buttons (`None` = not shown).
    pub fn footer_text(&self, c: Control) -> Option<&'static str> {
        let (sec, pri) = match self.step {
            Step::Choose => (Some(T::AsCancelar), Some(T::AsRevisarBtn)),
            Step::Review => match self.review {
                ReviewState::InProgress => (None, Some(T::AsCancelar)),
                ReviewState::Ready(ref r) if r.items > 0 => (Some(T::AsAtras), Some(T::AsContinuar)),
                _ => (None, Some(T::AsAtras)),
            },
            Step::Confirm => (None, Some(T::AsAtras)),
            Step::Running => (Some(if self.paused { T::AsReanudar } else { T::AsPausar }), Some(T::AsCancelarBorrado)),
            Step::Result => (None, Some(T::AsCerrar)),
        };
        match c {
            Control::Secondary => sec.map(t),
            Control::Primary => pri.map(t),
            _ => None,
        }
    }

    /// Can it be used? (disabled controls are dimmed and do not receive focus).
    pub fn enabled(&self, c: Control) -> bool {
        match c {
            Control::Primary => match self.step {
                Step::Choose => self.selection.items > 0,
                Step::Running => !self.cancelling,
                _ => true,
            },
            Control::Secondary if self.step == Step::Running => !self.cancelling,
            Control::Hold => self.understood,
            Control::Year(a) | Control::ExpandYear(a) => match self.period_action {
                PeriodAction::Delete => self.years.iter().any(|x| x.year == a && x.items > 0),
                PeriodAction::Keep => self.years.iter().any(|x| x.year == a && x.in_icloud > 0),
            },
            Control::Month(y, m) => {
                let months = criteria::by_months_for_year(&self.inventory, y, self.now);
                let slot = &months[(m - 1) as usize];
                match self.period_action {
                    PeriodAction::Delete => slot.items > 0,
                    PeriodAction::Keep => slot.in_icloud > 0,
                }
            }
            Control::ClearPeriods => !self.chosen_months.is_empty(),
            Control::SelectAllPeriods => !self.years.is_empty(),
            Control::Restore => !matches!(self.restore, RestoreState::InProgress),
            _ => true,
        }
    }

    /// Name for accessibility (and the focused window title).
    pub fn name(&self, c: Control) -> String {
        match c {
            Control::DaysMode => t(T::AsModoDias).into(),
            Control::TargetMode => t(T::AsModoMeta).into(),
            Control::TargetPreset(i) => format!("{} GB", TARGET_GB_PRESETS[i.min(TARGET_GB_PRESETS.len() - 1)]),
            Control::TargetOrderOldest => t(T::AsOrdenAntiguos).into(),
            Control::TargetOrderLargest => t(T::AsOrdenMayores).into(),
            Control::YearsMode => t(T::AsModoAnios).into(),
            Control::SelectAllPeriods => t(T::AsMarcarTodos).into(),
            Control::ClearPeriods => t(T::AsLimpiarSel).into(),
            Control::PeriodActionDelete => t(T::AsAccionBorrar).into(),
            Control::PeriodActionKeep => t(T::AsAccionConservar).into(),
            Control::MediaFilter(ReleaseMedia::All) => t(T::AsFiltroTodo).into(),
            Control::MediaFilter(ReleaseMedia::Videos) => t(T::AsFiltroVideos).into(),
            Control::MediaFilter(ReleaseMedia::Photos) => t(T::AsFiltroFotos).into(),
            Control::Preset(i) => format!("{} {}", t(T::AsUltimos), preset_text(i)),
            Control::Year(a) => a.to_string(),
            Control::ExpandYear(a) => format!("{a} >"),
            Control::BackToYears => t(T::AsTodosAnios).into(),
            Control::ToggleWholeYear(y) => {
                if self.selected_months_in_year(y) == 12 {
                    t(T::AsLimpiarAnio).into()
                } else {
                    t(T::AsTodoElAnio).into()
                }
            }
            Control::Month(y, m) => format!("{y:04}-{m:02}"),
            Control::ViewPhotos => t(T::AsVerFotos).into(),
            Control::ViewList => t(T::AsVerLista).into(),
            Control::OpenFolder => t(T::AsAbrirCarpetas).into(),
            Control::Understood => t(T::AsEntiendo).into(),
            Control::Hold => crate::i18n::tf(T::AsMantener, &[("b", &crate::tray::panel::bytes_dec(self.plan_bytes()))]),
            Control::HideToTray => t(T::AsSegundoPlano).into(),
            Control::ViewDeleted => t(T::AsVerBorrados).into(),
            Control::Restore => t(T::AsRestaurar).into(),
            Control::OpenIcloudPhotos => t(T::AsAbrirIcloud).into(),
            Control::Secondary | Control::Primary => self.footer_text(c).unwrap_or_default().into(),
        }
    }

    pub fn plan_bytes(&self) -> u64 {
        match &self.review {
            ReviewState::Ready(r) => r.bytes,
            _ => 0,
        }
    }

    // ---- Interaction ----

    /// Activates a control (click, Space, or Enter). Returns what to request from the tray.
    pub fn activate(&mut self, c: Control) -> Option<Action> {
        if !self.enabled(c) {
            return None;
        }
        self.focus = Some(c);
        match (self.step, c) {
            (_, Control::MediaFilter(m)) => {
                self.media = m;
                self.recalculate();
            }
            (_, Control::DaysMode) => {
                self.mode = Mode::Days;
                self.expanded_year = None;
                self.recalculate();
            }
            (_, Control::TargetMode) => {
                self.mode = Mode::Target;
                self.expanded_year = None;
                self.recalculate();
            }
            (_, Control::TargetPreset(i)) => {
                self.mode = Mode::Target;
                self.target_preset = i.min(TARGET_GB_PRESETS.len() - 1);
                self.target_custom_gb = None;
                self.recalculate();
            }
            (_, Control::TargetOrderOldest) => {
                self.mode = Mode::Target;
                self.target_largest_first = false;
                self.recalculate();
            }
            (_, Control::TargetOrderLargest) => {
                self.mode = Mode::Target;
                self.target_largest_first = true;
                self.recalculate();
            }
            (_, Control::YearsMode) => {
                self.mode = Mode::Years;
                self.recalculate();
            }
            (_, Control::SelectAllPeriods) => {
                self.mode = Mode::Years;
                for y in &self.years {
                    let eligible = match self.period_action {
                        PeriodAction::Delete => y.items > 0,
                        PeriodAction::Keep => y.in_icloud > 0,
                    };
                    if eligible {
                        for m in 1..=12 {
                            self.chosen_months.insert((y.year, m));
                        }
                    }
                }
                self.sync_chosen_years();
                self.recalculate();
            }
            (_, Control::ClearPeriods) => {
                self.mode = Mode::Years;
                self.chosen_months.clear();
                self.chosen_years.clear();
                self.recalculate();
            }
            (_, Control::PeriodActionDelete) => {
                self.mode = Mode::Years;
                self.period_action = PeriodAction::Delete;
                self.recalculate();
            }
            (_, Control::PeriodActionKeep) => {
                self.mode = Mode::Years;
                self.period_action = PeriodAction::Keep;
                self.recalculate();
            }
            (_, Control::Preset(i)) => {
                self.mode = Mode::Days;
                self.preset = i.min(DAY_PRESETS.len() - 1);
                self.recalculate();
            }
            (_, Control::Year(a)) | (_, Control::ToggleWholeYear(a)) => {
                self.mode = Mode::Years;
                let all_selected = self.selected_months_in_year(a) == 12;
                if all_selected {
                    for m in 1..=12 {
                        self.chosen_months.remove(&(a, m));
                    }
                } else {
                    for m in 1..=12 {
                        self.chosen_months.insert((a, m));
                    }
                }
                self.sync_chosen_years();
                self.recalculate();
            }
            (_, Control::ExpandYear(a)) => {
                self.mode = Mode::Years;
                self.expanded_year = Some(a);
            }
            (_, Control::BackToYears) => {
                self.expanded_year = None;
            }
            (_, Control::Month(y, m)) => {
                self.mode = Mode::Years;
                if !self.chosen_months.remove(&(y, m)) {
                    self.chosen_months.insert((y, m));
                }
                self.sync_chosen_years();
                self.recalculate();
            }
            (Step::Choose, Control::Secondary) => return Some(Action::Close),
            (Step::Choose, Control::Primary) => {
                self.step = Step::Review;
                self.review = ReviewState::InProgress;
                self.progress = None;
                self.focus = Some(Control::Primary);
                return Some(Action::Review(self.criteria()));
            }
            (Step::Review, Control::Primary) if self.review == ReviewState::InProgress => {
                self.step = Step::Choose;
                self.focus = Some(Control::Primary);
                return Some(Action::CancelReview);
            }
            (Step::Review, Control::Primary) if matches!(&self.review, ReviewState::Ready(r) if r.items > 0) => {
                self.step = Step::Confirm;
                self.understood = false;
                self.hold.reset();
                self.focus = Some(Control::Understood);
            }
            (Step::Review, Control::Primary | Control::Secondary) => {
                self.step = Step::Choose;
                self.focus = Some(Control::Primary);
                return Some(Action::Discard);
            }
            (_, Control::ViewPhotos) => {
                if let ReviewState::Ready(r) = &self.review {
                    return r.list.clone().map(Action::ShowPhotos);
                }
            }
            (_, Control::ViewList) => {
                if let ReviewState::Ready(r) = &self.review {
                    return r.list.clone().map(Action::OpenFile);
                }
            }
            (_, Control::OpenFolder) => return Some(Action::OpenFolder),
            (_, Control::Understood) => {
                self.understood = !self.understood;
                self.hold.reset();
            }
            (Step::Confirm, Control::Primary) => {
                self.step = Step::Review;
                self.focus = Some(Control::Primary);
            }
            (Step::Running, Control::Secondary) => {
                self.paused = !self.paused;
                return Some(Action::Pause(self.paused));
            }
            (Step::Running, Control::Primary) => {
                self.cancelling = true;
                return Some(Action::CancelDelete);
            }
            (Step::Running, Control::HideToTray) => return Some(Action::HideToTray),
            (_, Control::ViewDeleted) => return self.result.as_ref().and_then(|r| r.csv.clone()).map(Action::OpenFile),
            (_, Control::OpenIcloudPhotos) => return Some(Action::OpenUrl("https://www.icloud.com/photos/".into())),
            (_, Control::Restore) => match self.restore {
                RestoreState::Confirm => {
                    self.restore = RestoreState::InProgress;
                    return self.result.as_ref().map(|r| Action::Restore(r.session.clone()));
                }
                _ => self.restore = RestoreState::Confirm,
            },
            (Step::Result, Control::Primary) => return Some(Action::Close),
            _ => {}
        }
        None
    }

    /// Starts holding down the free-up button (mouse or keyboard).
    pub fn press_hold(&mut self, t: f64) {
        if self.step == Step::Confirm && self.understood {
            self.hold.press(t);
        }
    }

    pub fn release_hold(&mut self) {
        self.hold.release();
    }

    /// Advances time: when the hold completes, deletion starts.
    pub fn tick(&mut self, t: f64) -> Option<Action> {
        if self.step == Step::Confirm && self.hold.tick(t) {
            self.step = Step::Running;
            self.paused = false;
            self.cancelling = false;
            let (total, total_bytes) = match &self.review {
                ReviewState::Ready(r) => (r.items, r.bytes),
                _ => (0, 0),
            };
            let now = chrono::Utc::now().timestamp();
            self.progress = Some(ReleaseProgress {
                phase: crate::release_progress::ReleasePhase::Deleting,
                done: 0,
                total,
                bytes_done: 0,
                bytes_total: total_bytes,
                started_unix: now,
                updated_unix: now,
                deleted: 0,
                failed: 0,
                days: self.criteria().days(),
                per_sec: None,
                error: None,
                paused: false,
                cancelled: false,
                session: None,
                wait_until: None,
            });
            self.focus = Some(Control::Secondary);
            return Some(Action::Execute);
        }
        None
    }

    /// Tab / Shift+Tab: next enabled control.
    pub fn move_focus(&mut self, back: bool) {
        let list: Vec<Control> = self.controls().into_iter().map(|(c, _)| c).filter(|&c| self.enabled(c)).collect();
        if list.is_empty() {
            self.focus = None;
            return;
        }
        let i = self.focus.and_then(|f| list.iter().position(|&c| c == f));
        let n = list.len();
        let j = match (i, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.focus = Some(list[j]);
    }

    /// Arrow keys: within days or years, moves to (and selects, for days) the neighbor.
    pub fn arrow(&mut self, dx: i32, dy: i32) {
        match self.focus {
            Some(Control::Preset(i)) => {
                let j = (i as i32 + dx + dy).clamp(0, DAY_PRESETS.len() as i32 - 1) as usize;
                self.activate(Control::Preset(j));
            }
            Some(Control::Year(a)) => {
                let cols = self.year_columns();
                let Some(i) = self.years.iter().position(|x| x.year == a) else { return };
                let j = i as i32 + dx + dy * cols;
                if (0..self.years.len() as i32).contains(&j) {
                    self.focus = Some(Control::Year(self.years[j as usize].year));
                }
            }
            Some(Control::TargetPreset(i)) => {
                let j = (i as i32 + dx + dy).clamp(0, TARGET_GB_PRESETS.len() as i32 - 1) as usize;
                self.activate(Control::TargetPreset(j));
            }
            Some(Control::DaysMode) if dy > 0 => self.focus = Some(Control::TargetMode),
            Some(Control::TargetMode) if dy < 0 => self.focus = Some(Control::DaysMode),
            Some(Control::TargetMode) if dy > 0 => self.focus = Some(Control::YearsMode),
            Some(Control::YearsMode) if dy < 0 => self.focus = Some(Control::TargetMode),
            _ => {}
        }
    }

    pub fn event(&mut self, e: ReleaseEvent) {
        match e {
            ReleaseEvent::Plan(r) => {
                if self.step == Step::Review {
                    self.review = ReviewState::Ready(r);
                }
            }
            ReleaseEvent::ReviewFailed(m) => {
                if self.step == Step::Review {
                    self.review = ReviewState::Error(m);
                }
            }
            // Only if a plan was on screen: a late notice must not disturb a new review.
            ReleaseEvent::PlanExpired => {
                if matches!(self.step, Step::Review | Step::Confirm | Step::Running) && matches!(self.review, ReviewState::Ready(_)) {
                    self.step = Step::Review;
                    self.review = ReviewState::Expired;
                    self.progress = None;
                    self.understood = false;
                    self.paused = false;
                    self.cancelling = false;
                    self.hold.reset();
                    self.focus = Some(Control::Primary);
                }
            }
            ReleaseEvent::Finished(r) => {
                self.step = Step::Result;
                self.result = Some(r);
                self.restore = RestoreState::None;
                self.focus = Some(Control::Primary);
            }
            ReleaseEvent::Failed(m) => {
                self.step = Step::Review;
                self.review = ReviewState::Error(m);
            }
            ReleaseEvent::Restored { restored, failed } => self.restore = RestoreState::Done { restored, failed },
            ReleaseEvent::RestoreFailed(m) => self.restore = RestoreState::Error(m),
        }
    }
}

pub fn preset_text(i: usize) -> &'static str {
    t([T::Preset30, T::Preset90, T::Preset180, T::Preset365, T::Preset730, T::Preset1095][i.min(5)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{con_idioma, Idioma};

    const DAY: i64 = 86_400;
    const NOW: i64 = 2_000_000_000;

    fn row(year: i32, days_ago: i64) -> InventoryRow {
        row_ym(year, 6, days_ago)
    }

    fn row_ym(year: i32, month: u8, days_ago: i64) -> InventoryRow {
        InventoryRow { year, month, date_unix: NOW - days_ago * DAY, added_unix: None, personal: true, releasable: true, complete: true, bytes: 1_000, atypical: false, is_video: false }
    }

    fn wizard() -> Wizard {
        Wizard::new(vec![row(2026, 5), row(2025, 200), row(2024, 600), row(2024, 650), row(2019, 2500)], NOW)
    }

    #[test]
    fn hold_button_two_seconds() {
        let mut m = HoldButton::default();
        m.press(10.0);
        assert!(!m.tick(11.0));
        assert!((m.progress(11.0) - 0.5).abs() < 1e-9);
        m.release();
        assert_eq!(m.progress(11.5), 0.0, "releasing early cancels");
        m.press(20.0);
        m.press(21.0); // key repeat: does not reset
        assert!(m.is_pressed());
        assert!(m.tick(22.0));
        assert!(!m.tick(23.0), "only once");
        m.release();
        assert_eq!(m.progress(30.0), 1.0, "done stays done");
    }

    #[test]
    fn choosing_days_and_years_updates_selection_immediately() {
        let mut a = wizard();
        assert_eq!(a.selection().items, 4, "30 days: everything except 5 days ago");
        a.activate(Control::Preset(3)); // 1 year
        assert_eq!((a.criteria(), a.selection().items), (Criteria::KeepDays(365), 3));
        a.activate(Control::YearsMode);
        assert_eq!(a.selection().items, 0);
        assert!(!a.enabled(Control::Primary), "cannot continue without chosen years");
        assert!(!a.enabled(Control::Year(2026)), "2026 has nothing releasable yet");
        a.activate(Control::Year(2024));
        assert_eq!((a.selection().items, a.selection().bytes), (2, 2_000));
        a.activate(Control::Year(2024));
        assert!(a.chosen_years.is_empty(), "second click unchecks");
        assert_eq!(a.years.iter().map(|x| x.year).collect::<Vec<_>>(), vec![2026, 2025, 2024, 2019]);
    }

    #[test]
    fn keep_mode_with_whole_year_and_specific_months() {
        // Keep all of 2026 + Nov & Dec 2025 -> delete Oct 2025 and 2024.
        let inv = vec![
            row_ym(2026, 12, 5),   // last 30 days
            row_ym(2026, 4, 240),  // kept by 2026
            row_ym(2025, 12, 370), // kept by Dec 2025
            row_ym(2025, 11, 400), // kept by Nov 2025
            row_ym(2025, 10, 430), // freed
            row_ym(2024, 6, 900),  // freed
        ];
        let mut a = Wizard::new(inv, NOW);
        a.activate(Control::YearsMode);
        a.activate(Control::PeriodActionKeep);
        assert!(a.enabled(Control::Year(2026)), "in Keep mode, 2026 can be checked to keep it");
        a.activate(Control::Year(2026));
        a.activate(Control::ExpandYear(2025));
        a.activate(Control::Month(2025, 11));
        a.activate(Control::Month(2025, 12));
        a.activate(Control::BackToYears);
        assert_eq!(a.selected_months_in_year(2026), 12);
        assert_eq!(a.selected_months_in_year(2025), 2);
        assert_eq!((a.selection().items, a.selection().bytes), (2, 2_000));
        assert!(matches!(a.criteria(), Criteria::ExcludeMonths(_)));
    }

    #[test]
    fn full_flow_with_actions() {
        con_idioma(Idioma::Es, || {
            let mut a = wizard();
            let Some(Action::Review(c)) = a.activate(Control::Primary) else { panic!() };
            assert_eq!(c, Criteria::KeepDays(30));
            assert_eq!((a.step, a.footer_text(Control::Primary)), (Step::Review, Some("Cancelar")));
            a.event(ReleaseEvent::Plan(PlanSummary { items: 4, bytes: 4_000, list: Some("plan.csv".into()), ..Default::default() }));
            assert!(a.controls().iter().any(|(c, _)| *c == Control::ViewList));
            assert_eq!(a.activate(Control::ViewPhotos), Some(Action::ShowPhotos("plan.csv".into())));
            assert_eq!(a.activate(Control::ViewList), Some(Action::OpenFile("plan.csv".into())));
            a.activate(Control::Primary);
            assert_eq!(a.step, Step::Confirm);
            // Without the checkbox, holding does nothing.
            a.press_hold(0.0);
            assert_eq!(a.tick(5.0), None);
            a.activate(Control::Understood);
            a.press_hold(10.0);
            assert_eq!(a.tick(11.0), None);
            assert_eq!(a.tick(12.0), Some(Action::Execute));
            assert_eq!(a.step, Step::Running);
            assert_eq!(a.activate(Control::Secondary), Some(Action::Pause(true)));
            assert_eq!(a.footer_text(Control::Secondary), Some("Reanudar"));
            assert_eq!(a.activate(Control::Primary), Some(Action::CancelDelete));
            assert!(!a.enabled(Control::Primary));
            a.event(ReleaseEvent::Finished(FinalSummary { deleted: 3, bytes: 3_000, session: "s1".into(), cancelled: true, ..Default::default() }));
            assert_eq!(a.step, Step::Result);
            assert_eq!(a.activate(Control::Restore), None, "first asks to confirm");
            assert_eq!(a.activate(Control::Restore), Some(Action::Restore("s1".into())));
            a.event(ReleaseEvent::Restored { restored: 3, failed: 0 });
            assert!(!a.controls().iter().any(|(c, _)| *c == Control::Restore));
            assert_eq!(a.activate(Control::Primary), Some(Action::Close));
        });
    }

    #[test]
    fn going_back_discards_plan_and_errors() {
        con_idioma(Idioma::Es, || {
            let mut a = wizard();
            a.activate(Control::Primary);
            a.event(ReleaseEvent::Plan(PlanSummary::default()));
            assert_eq!(a.footer_text(Control::Primary), Some("Atrás"), "nothing to free: only back");
            assert_eq!(a.activate(Control::Primary), Some(Action::Discard));
            assert_eq!(a.step, Step::Choose);
            a.activate(Control::Primary);
            assert_eq!(a.activate(Control::Primary), Some(Action::CancelReview));
            a.activate(Control::Primary);
            a.event(ReleaseEvent::ReviewFailed("sin red".into()));
            assert_eq!(a.review, ReviewState::Error("sin red".into()));
        });
    }

    #[test]
    fn expired_plan_returns_to_review() {
        for confirmed in [false, true] {
            let mut a = wizard();
            a.activate(Control::Primary);
            a.event(ReleaseEvent::Plan(PlanSummary { items: 4, bytes: 4_000, ..Default::default() }));
            a.activate(Control::Primary);
            a.activate(Control::Understood);
            a.press_hold(0.0);
            if confirmed {
                assert_eq!(a.tick(2.0), Some(Action::Execute));
                assert_eq!(a.step, Step::Running);
            }
            a.event(ReleaseEvent::PlanExpired);
            assert_eq!((a.step, &a.review, &a.progress), (Step::Review, &ReviewState::Expired, &None));
            assert!(!a.understood);
            assert_eq!(a.tick(9.0), None, "an ongoing hold no longer confirms");
            // A new review is not disturbed by a late notice.
            a.activate(Control::Primary);
            assert_eq!(a.step, Step::Choose);
            assert!(matches!(a.activate(Control::Primary), Some(Action::Review(_))));
            a.event(ReleaseEvent::PlanExpired);
            assert_eq!(a.review, ReviewState::InProgress);
        }
    }

    #[test]
    fn keyboard_tab_and_arrows() {
        let mut a = wizard();
        a.move_focus(false);
        assert_eq!(a.focus, Some(Control::DaysMode));
        a.move_focus(false);
        assert_eq!(a.focus, Some(Control::Preset(0)));
        a.arrow(1, 0);
        assert_eq!((a.focus, a.preset), (Some(Control::Preset(1)), 1));
        a.move_focus(true);
        a.move_focus(true);
        a.move_focus(true);
        assert_eq!(a.focus, Some(Control::Primary), "Shift+Tab wraps around");
        a.activate(Control::YearsMode);
        a.move_focus(false);
        // Years with nothing releasable do not receive focus.
        assert_eq!(a.focus, Some(Control::Year(2025)));
        a.arrow(1, 0);
        assert_eq!(a.focus, Some(Control::Year(2024)));
        assert!(!a.name(Control::Preset(2)).is_empty());
    }

    #[test]
    fn controls_inside_window_and_non_overlapping() {
        let mut inv = Vec::new();
        for year in 2004..2027 {
            inv.push(row(year, (2027 - year as i64) * 365));
        }
        let mut a = Wizard::new(inv, NOW);
        a.activate(Control::YearsMode);
        for (size, step) in [(WIDTH, HEIGHT), (740, 700), (1366, 681), (2560, 1400)].into_iter().flat_map(|s| Step::ALL.map(|p| (s, p))) {
            a.size = size;
            a.step = step;
            a.review = ReviewState::Ready(PlanSummary { items: 1, list: Some("x".into()), ..Default::default() });
            a.result = Some(FinalSummary { deleted: 1, csv: Some("y".into()), ..Default::default() });
            let cs = a.controls();
            for (i, (c, r)) in cs.iter().enumerate() {
                assert!(r.x >= M && r.x + r.w <= size.0 - M + 1 && r.y >= CONTENT_Y && r.y + r.h <= size.1.max(HEIGHT), "{size:?} {step:?} {c:?} {r:?}");
                for (c2, r2) in &cs[i + 1..] {
                    let overlaps = r.x < r2.x + r2.w && r2.x < r.x + r.w && r.y < r2.y + r2.h && r2.y < r.y + r.h;
                    assert!(!overlaps, "{step:?}: {c:?} and {c2:?}");
                }
            }
        }
        let last = a.year_rect(a.years.len() - 1);
        assert!(last.y + last.h <= 500, "year grid fits above summary: {last:?}");
    }

    #[test]
    fn target_mode_media_filter_select_all_and_step_nav() {
        let mut v_big = row_ym(2023, 5, 800);
        v_big.is_video = true;
        v_big.bytes = 6_000_000_000;
        let mut p_old = row_ym(2021, 3, 1500);
        p_old.bytes = 4_000_000_000;
        let mut a = Wizard::new(vec![v_big, p_old], NOW);

        a.apply_target_gb(5, true);
        assert_eq!(a.mode, Mode::Target);
        assert_eq!(a.selection().items, 1, "largest-first 5 GB picks the 6 GB video");

        a.activate(Control::MediaFilter(ReleaseMedia::Photos));
        assert_eq!(a.selection().items, 1);
        assert_eq!(a.selection().photos, 1);

        a.activate(Control::MediaFilter(ReleaseMedia::All));
        a.activate(Control::YearsMode);
        a.activate(Control::SelectAllPeriods);
        assert_eq!(a.selection().items, 2);
        a.activate(Control::ClearPeriods);
        assert_eq!(a.selection().items, 0);

        a.activate(Control::SelectAllPeriods);
        let _ = a.activate(Control::Primary);
        a.event(ReleaseEvent::Plan(PlanSummary { items: 2, bytes: 10_000_000_000, ..Default::default() }));
        let _ = a.activate(Control::Primary);
        assert_eq!(a.step, Step::Confirm);
        assert_eq!(a.navigate_back_to(Step::Review), None);
        assert_eq!(a.step, Step::Review);
        assert_eq!(a.navigate_back_to(Step::Choose), Some(Action::Discard));
        assert_eq!(a.step, Step::Choose);
    }
}
