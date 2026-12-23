//! Tray progress panel logic (no drawing): texts, indicator, speed, and remaining time.
use crate::i18n::{decimal1, t, tf, T};
use crate::release_progress::{ReleasePhase, ReleaseProgress, Situation};
use crate::tray::state::{miles, Phase, UiState};
use std::collections::VecDeque;

/// Panel header indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indicator {
    Live,
    UpToDate,
    Waiting,
    Paused,
    SignIn,
    Attention,
    Error,
}

impl Indicator {
    pub fn text(self) -> &'static str {
        t(match self {
            Indicator::Live => T::IndVivo,
            Indicator::UpToDate => T::IndAlDia,
            Indicator::Waiting => T::IndEspera,
            Indicator::Paused => T::IndPausa,
            Indicator::SignIn => T::IndSesion,
            Indicator::Attention => T::IndAtencion,
            Indicator::Error => T::IndError,
        })
    }

    /// The dot pulses only while work is in progress.
    pub fn pulses(self) -> bool {
        self == Indicator::Live
    }
}

pub fn indicator(e: &UiState) -> Indicator {
    match &e.phase {
        Phase::Listing { .. } | Phase::Copying { .. } | Phase::Verifying { .. } | Phase::Mirroring { .. } => Indicator::Live,
        Phase::Idle if e.total == 0 || e.verified < e.total => Indicator::Waiting,
        Phase::Idle => Indicator::UpToDate,
        Phase::Paused => Indicator::Paused,
        Phase::SessionExpired => Indicator::SignIn,
        Phase::NoSpace | Phase::DestMissing | Phase::NoDest => Indicator::Attention,
        Phase::Error(_) => Indicator::Error,
    }
}

/// Average download speed over a moving window of samples (seconds, cumulative bytes).
#[derive(Debug, Default)]
pub struct Speedometer {
    samples: VecDeque<(f64, u64)>,
}

impl Speedometer {
    const WINDOW: f64 = 8.0;

    pub fn record(&mut self, t: f64, bytes: u64) {
        if let Some(&(_, b)) = self.samples.back() {
            if bytes < b {
                self.samples.clear();
            }
        }
        self.samples.push_back((t, bytes));
        while self.samples.len() > 2 && t - self.samples[1].0 >= Self::WINDOW {
            self.samples.pop_front();
        }
    }

    /// Bytes per second; `None` until at least one second of samples has been collected.
    pub fn bytes_per_sec(&self) -> Option<f64> {
        self.measure()
    }

    /// Start from scratch (new round).
    pub fn reset(&mut self) {
        self.samples.clear();
    }

    fn measure(&self) -> Option<f64> {
        let (&(t0, b0), &(t1, b1)) = (self.samples.front()?, self.samples.back()?);
        (t1 - t0 >= 1.0).then(|| (b1 - b0) as f64 / (t1 - t0))
    }
}

/// Number with decimal separator: one decimal below 10, integer from 10 upwards.
fn num(x: f64) -> String {
    if x < 10.0 && x.fract().abs() > 0.05 {
        decimal1(x)
    } else {
        miles(x.round() as u64)
    }
}

fn unit(b: u64) -> (f64, &'static str) {
    const K: f64 = 1000.0;
    match b as f64 {
        x if x >= K * K * K * K => (K * K * K * K, "TB"),
        x if x >= K * K * K => (K * K * K, "GB"),
        x if x >= K * K => (K * K, "MB"),
        x if x >= K => (K, "kB"),
        _ => (1.0, "B"),
    }
}

/// "108 of 210 GB": both figures in the unit of the larger one.
pub fn bytes_pair(a: u64, b: u64) -> String {
    let (u, name) = unit(a.max(b));
    let (x, y) = (a as f64 / u, b as f64 / u);
    // Below 10, both figures with one decimal so progress is visible.
    let f = |v: f64| if y < 10.0 && u > 1.0 { decimal1(v) } else { num(v) };
    tf(T::ParBytes, &[("a", &f(x)), ("b", &f(y)), ("u", &name)])
}

/// "12.4 MB/s"
pub fn speed(bps: f64) -> String {
    let (u, name) = unit(bps.max(0.0) as u64);
    let x = bps.max(0.0) / u;
    let figure = if x < 100.0 { decimal1(x) } else { miles(x.round() as u64) };
    format!("{figure} {name}/s")
}

/// "~58 min", "~2 h 10 min", "~3 days", "less than 1 min"
pub fn duration(seconds: u64) -> String {
    let min = seconds.div_ceil(60);
    if seconds < 60 {
        t(T::MenosDeUnMin).into()
    } else if min < 60 {
        tf(T::DurMin, &[("m", &min)])
    } else if min < 48 * 60 {
        let (h, m) = (min / 60, min % 60);
        if m == 0 {
            tf(T::DurH, &[("h", &h)])
        } else {
            tf(T::DurHMin, &[("h", &h), ("m", &m)])
        }
    } else {
        tf(T::DurDias, &[("d", &min.div_ceil(24 * 60))])
    }
}

/// "~58 min remaining"
pub fn remaining(seconds: u64) -> String {
    if seconds < 60 {
        t(T::RestanteMenos).into()
    } else {
        tf(T::Restantes, &[("d", &duration(seconds))])
    }
}

/// "5 min ago"
pub fn ago(seconds: i64) -> String {
    let s = seconds.max(0);
    match s {
        0..=59 => t(T::HaceMomento).into(),
        60..=3599 => tf(T::HaceMin, &[("n", &(s / 60))]),
        3600..=86399 => tf(T::HaceH, &[("n", &(s / 3600))]),
        _ if s / 86400 == 1 => t(T::HaceDia).into(),
        _ => tf(T::HaceDias, &[("n", &(s / 86400))]),
    }
}

/// Is a new round starting? (to reset speed and remaining time)
pub fn is_new_round(before: &UiState, after: &UiState) -> bool {
    let listing = matches!(after.phase, Phase::Listing { .. });
    listing && !matches!(before.phase, Phase::Listing { .. }) || after.working() && !before.working()
}

/// Primary panel button action, depending on state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryAction {
    Pause,
    Resume,
    CheckNow,
    SignIn,
}

impl PrimaryAction {
    pub fn text(self) -> &'static str {
        t(match self {
            PrimaryAction::Pause => T::BotPausar,
            PrimaryAction::Resume => T::BotReanudar,
            PrimaryAction::CheckNow => T::BotRevisar,
            PrimaryAction::SignIn => T::BotSesion,
        })
    }
}

pub fn primary_action(e: &UiState) -> PrimaryAction {
    match e.phase {
        _ if e.working() => PrimaryAction::Pause,
        Phase::Paused => PrimaryAction::Resume,
        Phase::SessionExpired => PrimaryAction::SignIn,
        _ => PrimaryAction::CheckNow,
    }
}

/// Measurements taken in the UI (not provided by the engine).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Measurements {
    /// Current download speed (moving window).
    pub bytes_per_sec: Option<f64>,
    /// iCloud listing rate (moving window).
    pub items_per_sec: Option<f64>,
    /// Average speed of the last round that downloaded anything.
    pub last_round_avg: Option<f64>,
}

/// Average speed of a round: bytes downloaded between start and finish.
#[derive(Debug, Default)]
pub struct RoundAverage {
    start: Option<(f64, u64)>,
    average: Option<f64>,
}

impl RoundAverage {
    pub fn start(&mut self, t: f64, bytes: u64) {
        self.start = Some((t, bytes));
    }

    /// At the end of the round; if nothing was downloaded, keep the previous average.
    pub fn finish(&mut self, t: f64, bytes: u64) {
        if let Some((t0, b0)) = self.start.take() {
            if bytes > b0 && t > t0 {
                self.average = Some((bytes - b0) as f64 / (t - t0));
            }
        }
    }

    pub fn average(&self) -> Option<f64> {
        self.average
    }
}

/// "~1,250 items/min"
pub fn rate(items_per_sec: f64) -> String {
    tf(T::Ritmo, &[("n", &miles((items_per_sec * 60.0).round() as u64))])
}

/// Everything shown by the panel, already formatted as text.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub indicator: Indicator,
    pub title: String,
    /// Bar fraction (0–1); `None` = indeterminate bar (listing).
    pub fraction: Option<f64>,
    /// Round progress (or, when idle, last and next check).
    pub line: String,
    /// Copied and verified fraction of the library (0–1), and its number of files.
    pub library: f64,
    pub verified: u64,
    /// Totals for the entire photo library.
    pub total_line: String,
    pub now: String,
    /// "Speed", "Rate" (listing), or "Average speed" (idle).
    pub speed_label: &'static str,
    pub speed: String,
    pub listing: String,
    pub errors: String,
    pub primary: PrimaryAction,
    /// "Free up space" section (only if one is running or finished less than a day ago).
    pub release: Option<ReleaseView>,
    /// "Free up space…" button in the footer: shown when everything is copied and verified.
    pub release_button: bool,
}

/// Color tone of the free-up-space section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseTone {
    /// In progress (amber).
    Active,
    /// Finished cleanly (green).
    Done,
    /// Failed or interrupted.
    Problem,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseView {
    pub title: String,
    pub subtitle: String,
    /// `None` = indeterminate bar.
    pub fraction: Option<f64>,
    pub line: String,
    pub line2: String,
    pub tone: ReleaseTone,
}

/// "74.7 GB": one decimal below 100 in its unit.
pub fn bytes_dec(b: u64) -> String {
    let (u, name) = unit(b);
    format!("{} {name}", dec(b as f64 / u, u > 1.0))
}

/// "16.1 of 74.7 GB": both figures in the unit of the larger one, one decimal below 100.
pub fn bytes_pair_dec(a: u64, b: u64) -> String {
    let (u, name) = unit(a.max(b));
    let large = b as f64 / u >= 100.0;
    let f = |v: u64| dec(v as f64 / u, u > 1.0 && !large);
    tf(T::ParBytes, &[("a", &f(a)), ("b", &f(b)), ("u", &name)])
}

fn dec(x: f64, decimal: bool) -> String {
    if decimal && x < 100.0 {
        decimal1(x)
    } else {
        miles(x.round() as u64)
    }
}

fn pct(p: &ReleaseProgress) -> u64 {
    p.fraction().map(|f| (f * 100.0).floor() as u64).unwrap_or(0)
}

/// Panel section for a release saved in the registry; `None` if there is nothing to show.
pub fn release_view(p: &ReleaseProgress, now_unix: i64) -> Option<ReleaseView> {
    let sit = p.situation(now_unix)?;
    let apple_wait = p.wait_until.filter(|_| p.phase == ReleasePhase::Deleting);
    let eta = p
        .remaining_secs()
        .filter(|_| !p.paused && apple_wait.is_none())
        .map(|s| format!(" · {}", duration(s)))
        .unwrap_or_default();
    let when = ago(now_unix - p.updated_unix);
    let v = match sit {
        Situation::InProgress => {
            let (subtitle, fraction, line) = match p.phase {
                ReleasePhase::Listing if p.total > 0 && p.done > p.total => (
                    T::LibConsultando,
                    None,
                    tf(T::LibListandoMasDe, &[("v", &miles(p.done)), ("t", &miles(p.total)), ("eta", &eta)]),
                ),
                ReleasePhase::Listing if p.total > 0 => (
                    T::LibConsultando,
                    p.fraction(),
                    tf(T::LibListandoDe, &[("v", &miles(p.done)), ("t", &miles(p.total)), ("eta", &eta)]),
                ),
                ReleasePhase::Listing => (T::LibConsultando, None, tf(T::LibVistos, &[("n", &miles(p.done))])),
                _ => (
                    match p.phase {
                        ReleasePhase::Deleting if p.paused => T::LibPausa,
                        ReleasePhase::Deleting => T::LibBorrando,
                        _ => T::LibComprobando,
                    },
                    p.fraction().or(Some(0.0)),
                    format!("{} / {} · {} % · {}{eta}", miles(p.done), miles(p.total), pct(p), bytes_pair_dec(p.bytes_done, p.bytes_total)),
                ),
            };
            let line2 = match p.phase {
                ReleasePhase::Deleting if p.failed > 0 => tf(T::LibFallidosReintento, &[("n", &miles(p.failed))]),
                ReleasePhase::Deleting => t(T::LibVanAPapelera).into(),
                _ => tf(T::LibConserva, &[("d", &p.days)]),
            };
            let subtitle = match apple_wait {
                Some(h) if h > now_unix => tf(T::LibEsperaApple, &[("d", &duration((h - now_unix) as u64))]),
                Some(_) => t(T::LibEsperaAppleYa).into(),
                None => t(subtitle).into(),
            };
            ReleaseView { title: t(T::LibTitulo).into(), subtitle, fraction, line, line2, tone: ReleaseTone::Active }
        }
        Situation::Confirming => ReleaseView {
            title: t(T::LibTitulo).into(),
            subtitle: t(T::LibEsperando).into(),
            fraction: Some(0.0),
            line: tf(T::LibListos, &[("n", &miles(p.total)), ("b", &bytes_dec(p.bytes_total))]),
            line2: t(T::LibConfirma).into(),
            tone: ReleaseTone::Active,
        },
        Situation::Finished if p.cancelled => ReleaseView {
            title: t(T::LibTituloCancelado).into(),
            subtitle: tf(T::LibCancelada, &[("hace", &when)]),
            fraction: p.fraction(),
            line: tf(T::LibLiberadosParcial, &[("b", &bytes_dec(p.bytes_done)), ("h", &miles(p.deleted)), ("t", &miles(p.total))]),
            line2: t(T::LibVacia).into(),
            tone: ReleaseTone::Done,
        },
        Situation::Finished => {
            let mut subtitle = tf(T::LibTerminado, &[("hace", &when)]);
            if p.failed > 0 {
                subtitle.push_str(&tf(T::LibNoBorrados, &[("n", &miles(p.failed))]));
            }
            let freed = if p.deleted == 1 { T::LibLiberados1 } else { T::LibLiberadosN };
            ReleaseView {
                title: t(T::LibTituloHecho).into(),
                subtitle,
                fraction: Some(1.0),
                line: tf(freed, &[("b", &bytes_dec(p.bytes_done)), ("n", &miles(p.deleted))]),
                line2: t(T::LibVacia).into(),
                tone: ReleaseTone::Done,
            }
        }
        Situation::Failed | Situation::Interrupted => {
            let subtitle = match (&p.error, sit) {
                (Some(e), Situation::Failed) => tf(T::LibFalloMotivo, &[("hace", &when), ("e", e)]),
                (None, Situation::Failed) => tf(T::LibFallo, &[("hace", &when)]),
                _ => tf(T::LibDetenido, &[("hace", &when)]),
            };
            let line = if p.deleted > 0 {
                tf(T::LibBorradosDe, &[("h", &miles(p.deleted)), ("t", &miles(p.total)), ("b", &bytes_dec(p.bytes_done))])
            } else {
                t(T::LibNadaBorrado).into()
            };
            ReleaseView {
                title: t(T::LibTituloProblema).into(),
                subtitle,
                fraction: p.fraction().filter(|_| p.deleted > 0),
                line,
                line2: t(T::LibReintentar).into(),
                tone: ReleaseTone::Problem,
            }
        }
    };
    Some(ReleaseView { fraction: v.fraction.map(|f| f.clamp(0.0, 1.0)), ..v })
}

/// Tooltip text while freeing space (only when running); `None` otherwise.
pub fn release_tray_text(p: &ReleaseProgress, now_unix: i64) -> Option<String> {
    let (d, total) = (miles(p.done), miles(p.total));
    let text = match (p.situation(now_unix)?, p.phase) {
        (Situation::Confirming, _) => t(T::TipConfirmacion).to_string(),
        (Situation::InProgress, ReleasePhase::Listing) => tf(T::TipConsultando, &[("n", &d)]),
        (Situation::InProgress, ReleasePhase::Reverifying) => tf(T::TipComprobando, &[("h", &d), ("t", &total)]),
        (Situation::InProgress, _) if p.paused => tf(T::TipEnPausa, &[("h", &d), ("t", &total)]),
        (Situation::InProgress, _) if p.wait_until.is_some() => tf(T::TipEsperaApple, &[("h", &d), ("t", &total)]),
        (Situation::InProgress, _) => {
            let eta = p.remaining_secs().map(|s| format!(" · {}", duration(s))).unwrap_or_default();
            tf(T::TipBorrando, &[("h", &d), ("t", &total), ("p", &pct(p)), ("eta", &eta)])
        }
        _ => return None,
    };
    Some(text)
}

/// Singular or plural text with the number in `{n}`.
fn plural(n: u64, one: T, many: T) -> String {
    tf(if n == 1 { one } else { many }, &[("n", &miles(n))])
}

/// Recomputed from scratch on each refresh from live state (nothing is stored between calls).
pub fn view(e: &UiState, m: Measurements, now_unix: i64) -> View {
    let d = &e.detail;
    let ind = indicator(e);
    let spd = m.bytes_per_sec.filter(|v| e.working() && *v > 0.0);
    let list_rate = m.items_per_sec.filter(|v| *v > 0.0);
    let title = match &e.phase {
        Phase::Listing { .. } if d.refreshing_links => t(T::TitRenovando).to_string(),
        Phase::Listing { seen: 0 } => t(T::TitRevisando).to_string(),
        Phase::Listing { seen } => tf(T::TitRevisandoN, &[("n", &miles(*seen as u64))]),
        Phase::Copying { total, .. } => {
            let n = d.round.as_ref().map(|r| r.files).unwrap_or(*total as u64);
            plural(n, T::TitCopiando1, T::TitCopiandoN)
        }
        Phase::Verifying { .. } => t(T::TitVerificando).into(),
        Phase::Mirroring { .. } => t(T::TitSegunda).into(),
        // Only claims the photos are safe when every file is copied and verified.
        Phase::Idle if ind == Indicator::UpToDate && e.total > 0 && e.verified >= e.total && d.with_error == 0 => t(T::TitAlDia).into(),
        Phase::Idle if e.total == 0 => t(T::TitVacio).into(),
        Phase::Idle => t(T::TitEspera).into(),
        Phase::Paused => t(T::TitPausa).into(),
        Phase::SessionExpired => t(T::TitSesion).into(),
        Phase::NoSpace => t(T::TitSinEspacio).into(),
        Phase::DestMissing => t(T::TitSinDestino).into(),
        Phase::NoDest => t(T::TitElige).into(),
        Phase::Error(_) => t(T::TitFallo).into(),
    };
    let total_fraction = if d.total_bytes > 0 { d.verified_bytes as f64 / d.total_bytes as f64 } else { 0.0 };
    let checks = || {
        let mut parts = Vec::new();
        if let Some(u) = d.last_listing {
            parts.push(tf(T::UltimaRevision, &[("hace", &ago(now_unix - u))]));
        }
        if let Some(p) = d.next_round.filter(|&p| p > now_unix) {
            let key = if parts.is_empty() { T::ProximaMay } else { T::ProximaMin };
            parts.push(tf(key, &[("d", &duration((p - now_unix) as u64))]));
        }
        if parts.is_empty() {
            t(T::NuncaRevisado).to_string()
        } else {
            parts.join(" · ")
        }
    };
    let (fraction, line) = match &e.phase {
        // With a previous listing, its size serves as the expected total and the bar advances.
        Phase::Listing { seen } => match d.expected_listing.filter(|&p| p > 0) {
            Some(p) => {
                let v = *seen as u64;
                let mut l = if v > p {
                    tf(T::ListandoMasQuePrevisto, &[("v", &miles(v)), ("p", &miles(p))])
                } else {
                    tf(T::ListandoPrevisto, &[("v", &miles(v)), ("p", &miles(p))])
                };
                if let (Some(r), true) = (list_rate, v < p) {
                    l.push_str(" · ");
                    l.push_str(&remaining(((p - v) as f64 / r) as u64));
                }
                (Some(v as f64 / p as f64), l)
            }
            None => (None, t(T::BuscandoNuevos).to_string()),
        },
        Phase::Copying { done, total } => match &d.round {
            Some(r) if r.bytes > 0 => {
                let bytes_done = d
                    .verified_bytes
                    .saturating_sub(r.base_bytes)
                    .saturating_add(d.in_flight_bytes)
                    .min(r.bytes);
                let f = bytes_done as f64 / r.bytes as f64;
                let mut l = format!("{} % · {}", (f * 100.0).floor() as u64, bytes_pair(bytes_done, r.bytes));
                if let (Some(v), true) = (spd, bytes_done < r.bytes) {
                    l.push_str(" · ");
                    l.push_str(&remaining(((r.bytes - bytes_done) as f64 / v) as u64));
                }
                (Some(f), l)
            }
            _ => {
                let f = if *total > 0 { *done as f64 / *total as f64 } else { 0.0 };
                (Some(f), tf(T::ArchivosDe, &[("h", &miles(*done as u64)), ("t", &miles(*total as u64))]))
            }
        },
        Phase::Verifying { done, total } | Phase::Mirroring { done, total } => (
            Some(if *total > 0 { *done as f64 / *total as f64 } else { 0.0 }),
            tf(T::RevisadosDe, &[("h", &miles(*done as u64)), ("t", &miles(*total as u64))]),
        ),
        Phase::Error(m) => (Some(total_fraction), m.chars().take(90).collect()),
        _ => (Some(total_fraction), checks()),
    };
    let total_line = if e.total > 0 {
        tf(T::Fototeca, &[("v", &miles(e.verified)), ("t", &miles(e.total)), ("b", &bytes_pair(d.verified_bytes, d.total_bytes))])
    } else {
        t(T::FototecaVacia).into()
    };
    let pending = e.total.saturating_sub(e.verified);
    let now = match (&e.phase, &d.current) {
        (Phase::Listing { .. }, _) if d.refreshing_links => t(T::AhoraRenovando).to_string(),
        (Phase::Listing { .. }, _) => t(T::AhoraConsultando).into(),
        (Phase::Copying { .. }, Some(a)) => a.clone(),
        (Phase::Copying { .. }, None) => t(T::AhoraPreparando).into(),
        (Phase::Verifying { .. }, _) => t(T::AhoraComprobando).into(),
        (Phase::Mirroring { .. }, _) => t(T::AhoraSegunda).into(),
        (Phase::Idle, _) if e.total == 0 => t(T::AhoraPrimera).into(),
        (Phase::Idle, _) if pending == 0 => t(T::AhoraNada).into(),
        (Phase::Idle | Phase::Paused, _) if pending > 0 => plural(pending, T::Pendiente1, T::PendientesN),
        (Phase::Paused, _) => t(T::AhoraNada).into(),
        (Phase::SessionExpired, _) => t(T::AhoraSesion).into(),
        (Phase::NoSpace, _) => t(T::AhoraEspacio).into(),
        (Phase::DestMissing, _) => t(T::AhoraDisco).into(),
        (Phase::NoDest, _) => t(T::AhoraMenu).into(),
        (Phase::Error(_), _) => t(T::AhoraReintento).into(),
        (Phase::Idle, _) => t(T::AhoraNada).into(),
    };
    let (speed_label, speed_txt) = match &e.phase {
        Phase::Listing { .. } => (t(T::EtqRitmo), list_rate.map(rate).unwrap_or_else(|| t(T::Midiendo).into())),
        Phase::Copying { .. } => (t(T::EtqVelocidad), spd.map(speed).unwrap_or_else(|| t(T::Midiendo).into())),
        Phase::Verifying { .. } | Phase::Mirroring { .. } => (t(T::EtqVelocidad), t(T::SinDescargasComprueba).into()),
        _ => (
            t(T::EtqMedia),
            m.last_round_avg.map(|v| tf(T::UltimaRonda, &[("v", &speed(v))])).unwrap_or_else(|| t(T::SinDescargas).into()),
        ),
    };
    View {
        indicator: ind,
        title,
        fraction: fraction.map(|f| f.clamp(0.0, 1.0)),
        line,
        library: total_fraction.clamp(0.0, 1.0),
        verified: e.verified,
        total_line,
        now,
        speed_label,
        speed: speed_txt,
        listing: d.last_listing.map(|u| ago(now_unix - u)).unwrap_or_else(|| t(T::Nunca).into()),
        errors: miles(d.with_error),
        primary: primary_action(e),
        release: None,
        release_button: ind == Indicator::UpToDate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{con_idioma, Idioma};
    use crate::registry::Progress;
    use crate::tray::state::{Detail, Round};

    #[test]
    fn formats() {
        con_idioma(Idioma::Es, || {
            assert_eq!(bytes_pair(108_400_000_000, 210_000_000_000), "108 de 210 GB");
            assert_eq!(bytes_pair(1_500_000_000, 2_000_000_000), "1,5 de 2,0 GB");
            assert_eq!(bytes_pair(0, 0), "0 de 0 B");
            assert_eq!(speed(12_400_000.0), "12,4 MB/s");
            assert_eq!(speed(850_000.0), "850 kB/s");
            assert_eq!(speed(2_000_000.0), "2,0 MB/s");
            assert_eq!(remaining(30), "menos de 1 min restante");
            assert_eq!(remaining(58 * 60), "~58 min restantes");
            assert_eq!(remaining(2 * 3600 + 10 * 60), "~2 h 10 min restantes");
            assert_eq!(remaining(3 * 86400), "~3 días restantes");
            assert_eq!(duration(3 * 3600 + 55 * 60), "~3 h 55 min");
            assert_eq!(ago(10), "hace un momento");
            assert_eq!(ago(5 * 60 + 3), "hace 5 min");
            assert_eq!(ago(3 * 3600), "hace 3 h");
            assert_eq!(ago(86400 + 5), "hace 1 día");
            assert_eq!(ago(3 * 86400), "hace 3 días");
        });
    }

    #[test]
    fn speedometer_moving_window_and_reset() {
        let mut v = Speedometer::default();
        v.record(0.0, 0);
        assert_eq!(v.bytes_per_sec(), None);
        v.record(1.0, 1_000_000);
        assert_eq!(v.bytes_per_sec(), Some(1_000_000.0));
        for s in 2..=20 {
            v.record(s as f64, 1_000_000 + (s as u64 - 1) * 3_000_000);
        }
        // Old samples (at 1 MB/s) have left the window.
        assert_eq!(v.bytes_per_sec(), Some(3_000_000.0));
        // A counter going backwards resets the measurement.
        v.record(21.0, 5);
        assert_eq!(v.bytes_per_sec(), None);
        // New round: does not carry over the previous speed.
        v.record(22.0, 9_000_005);
        assert!(v.bytes_per_sec().is_some());
        v.reset();
        v.record(100.0, 9_000_005);
        assert_eq!(v.bytes_per_sec(), None);
    }

    fn progress(verified: u64, parts: u64, bv: u64, bt: u64) -> Progress {
        Progress { parts, verified, with_error: 0, total_bytes: bt, verified_bytes: bv, last_listing: Some(1000) }
    }

    #[test]
    fn first_backup_listing_copying_and_idle() {
        con_idioma(Idioma::Es, || {
            const GB: u64 = 1_000_000_000;
            // Listing: indeterminate bar and seen counter.
            let mut e = UiState::with_progress(Phase::Listing { seen: 1200 }, &progress(0, 0, 0, 0));
            let v = view(&e, Measurements::default(), 1000);
            assert_eq!((v.title.as_str(), v.fraction, v.primary), ("Buscando fotos nuevas… (1.200 vistos)", None, PrimaryAction::Pause));
            assert_eq!(v.total_line, "Fototeca: aún vacía");
            assert_eq!(v.indicator, Indicator::Live);
            // Copying: bar tracks the round's work.
            e.phase = Phase::Copying { done: 5, total: 210 };
            e.update_progress(&progress(108, 210, 108 * GB, 210 * GB));
            e.detail.round = Some(Round { files: 210, bytes: 210 * GB, base_bytes: 0 });
            e.detail.current = Some("IMG_1 (original)".into());
            let v = view(&e, Measurements { bytes_per_sec: Some(29_310_000.0), ..Measurements::default() }, 1300);
            assert_eq!(v.title, "Guardando 210 archivos nuevos");
            assert_eq!(v.line, "51 % · 108 de 210 GB · ~58 min restantes");
            assert_eq!(v.total_line, "Fototeca: 108 de 210 archivos · 108 de 210 GB");
            assert_eq!((v.now.as_str(), v.speed.as_str(), v.listing.as_str()), ("IMG_1 (original)", "29,3 MB/s", "hace 5 min"));
            // Idle: up to date, with last and next check; "Check for new photos" button.
            let mut e = UiState::with_progress(Phase::Idle, &progress(210, 210, 210 * GB, 210 * GB));
            e.detail.next_round = Some(1000 + 4 * 3600);
            let v = view(&e, Measurements { bytes_per_sec: Some(5.0), ..Measurements::default() }, 1000 + 5 * 60);
            assert_eq!((v.title.as_str(), v.indicator, v.speed.as_str()), ("Tus fotos están a salvo", Indicator::UpToDate, "— (sin descargas recientes)"));
            assert_eq!(v.line, "Revisado hace 5 min · próxima en ~3 h 55 min");
            assert_eq!((v.fraction, v.primary), (Some(1.0), PrimaryAction::CheckNow));
        });
    }

    #[test]
    fn second_round_with_new_photos_shows_its_own_progress() {
        con_idioma(Idioma::Es, || {
            const MB: u64 = 1_000_000;
            // Everything was already backed up (1000 files, 5000 MB); 20 new 4 MB files appear.
            let before = UiState::with_progress(Phase::Idle, &progress(1000, 1000, 5000 * MB, 5000 * MB));
            let listing = UiState::with_progress(Phase::Listing { seen: 0 }, &progress(1000, 1000, 5000 * MB, 5000 * MB));
            assert!(is_new_round(&before, &listing));
            let mut e = UiState::with_progress(Phase::Copying { done: 5, total: 20 }, &progress(1005, 1020, 5020 * MB, 5080 * MB));
            assert!(!is_new_round(&listing, &e));
            e.detail.round = Some(Round { files: 20, bytes: 80 * MB, base_bytes: 5000 * MB });
            let v = view(&e, Measurements::default(), 2000);
            assert_eq!(v.title, "Guardando 20 archivos nuevos");
            // The round is at 25% (not 99.9% of the whole library)...
            assert_eq!(v.fraction, Some(0.25));
            assert_eq!(v.line, "25 % · 20 de 80 MB");
            // ...and totals grew with the new items.
            assert_eq!(v.total_line, "Fototeca: 1.005 de 1.020 archivos · 5,0 de 5,1 GB");
            // Finishing and going idle is not starting a round; listing again is.
            let end = UiState::with_progress(Phase::Idle, &progress(1020, 1020, 5080 * MB, 5080 * MB));
            assert!(!is_new_round(&e, &end));
            assert!(is_new_round(&e, &listing));
        });
    }

    #[test]
    fn indicators_and_primary_button() {
        con_idioma(Idioma::Es, || {
            let base = progress(1, 2, 1, 2);
            let with = |f: Phase| UiState::with_progress(f, &base);
            assert_eq!(indicator(&with(Phase::Idle)), Indicator::Waiting);
            assert_eq!((indicator(&with(Phase::Paused)), primary_action(&with(Phase::Paused))), (Indicator::Paused, PrimaryAction::Resume));
            assert_eq!((indicator(&with(Phase::SessionExpired)), primary_action(&with(Phase::SessionExpired))), (Indicator::SignIn, PrimaryAction::SignIn));
            assert_eq!(indicator(&with(Phase::NoSpace)), Indicator::Attention);
            assert_eq!(indicator(&with(Phase::Error("x".into()))), Indicator::Error);
            assert_eq!(primary_action(&with(Phase::Verifying { done: 1, total: 2 })), PrimaryAction::Pause);
            let without = UiState { detail: Detail { last_listing: None, ..Detail::default() }, ..with(Phase::Idle) };
            assert_eq!(view(&without, Measurements::default(), 0).line, "Todavía no hemos revisado tu iCloud");
        });
    }

    #[test]
    fn relisting_after_expired_links_is_explained() {
        con_idioma(Idioma::Es, || {
            let mut e = UiState::with_progress(Phase::Listing { seen: 300 }, &progress(1, 2, 1, 2));
            e.detail.refreshing_links = true;
            let v = view(&e, Measurements::default(), 1000);
            assert_eq!((v.title.as_str(), v.indicator), ("Reconectando con iCloud…", Indicator::Live));
            assert_eq!(e.text(), "Reconectando con iCloud… (300 vistos)");
        });
    }

    #[test]
    fn listing_with_previous_listing_gives_bar_rate_and_time() {
        con_idioma(Idioma::Es, || {
            let mut e = UiState::with_progress(Phase::Listing { seen: 3225 }, &progress(19_000, 19_570, 1, 2));
            e.detail.expected_listing = Some(19_570);
            let m = Measurements { items_per_sec: Some(1000.0 / 60.0), ..Measurements::default() };
            let v = view(&e, m, 1000);
            assert_eq!(v.now, "Leyendo tu fototeca de iCloud");
            assert_eq!((v.speed_label, v.speed.as_str()), ("Ritmo", "~1.000 elementos/min"));
            assert_eq!(v.line, "3.225 de ~19.570 · ~17 min restantes");
            assert!((v.fraction.unwrap() - 3225.0 / 19570.0).abs() < 1e-9);
            // Without measured rate yet.
            let v = view(&e, Measurements::default(), 1000);
            assert_eq!((v.line.as_str(), v.speed.as_str()), ("3.225 de ~19.570", "midiendo…"));
            // First listing (no previous): indeterminate bar.
            e.detail.expected_listing = None;
            let v = view(&e, m, 1000);
            assert_eq!((v.fraction, v.line.as_str()), (None, "Buscando fotos y vídeos nuevos"));
            // Refreshing links.
            e.detail.refreshing_links = true;
            assert_eq!(view(&e, m, 1000).now, "Reconectando con iCloud");
        });
    }

    #[test]
    fn idle_rows_have_content() {
        con_idioma(Idioma::Es, || {
            let up_to_date = UiState::with_progress(Phase::Idle, &progress(10, 10, 10, 10));
            let v = view(&up_to_date, Measurements::default(), 1000);
            assert_eq!((v.now.as_str(), v.speed_label, v.speed.as_str()), ("Nada pendiente. Todo en orden.", "Velocidad", "— (sin descargas recientes)"));
            let m = Measurements { last_round_avg: Some(12_300_000.0), ..Measurements::default() };
            assert_eq!(view(&up_to_date, m, 1000).speed, "12,3 MB/s (última copia)");
            let waiting = UiState::with_progress(Phase::Idle, &progress(7, 10, 7, 10));
            assert_eq!(view(&waiting, m, 1000).now, "Faltan 3 archivos por guardar");
            let paused = UiState::with_progress(Phase::Paused, &progress(9, 10, 9, 10));
            assert_eq!(view(&paused, m, 1000).now, "Falta 1 archivo por guardar");
            let empty = UiState::with_progress(Phase::Idle, &progress(0, 0, 0, 0));
            assert_eq!(view(&empty, m, 1000).now, "La primera revisión empezará enseguida");
            for f in [Phase::SessionExpired, Phase::NoSpace, Phase::DestMissing, Phase::NoDest, Phase::Error("x".into())] {
                let v = view(&UiState::with_progress(f, &progress(1, 2, 1, 2)), m, 1000);
                assert!(!v.now.contains('—') && !v.speed.contains('—'), "{v:?}");
            }
            // Copying without measurement yet: "midiendo…", never a dash.
            let c = UiState::with_progress(Phase::Copying { done: 0, total: 3 }, &progress(0, 3, 0, 3));
            let v = view(&c, Measurements::default(), 1000);
            assert_eq!((v.now.as_str(), v.speed.as_str()), ("Preparando tus archivos", "midiendo…"));
        });
    }

    #[test]
    fn round_average() {
        let mut m = RoundAverage::default();
        assert_eq!(m.average(), None);
        m.start(10.0, 1_000);
        m.finish(20.0, 101_000);
        assert_eq!(m.average(), Some(10_000.0));
        // A round with no downloads does not clear the previous average.
        m.start(30.0, 101_000);
        m.finish(40.0, 101_000);
        assert_eq!(m.average(), Some(10_000.0));
        // Finishing without starting does nothing.
        m.finish(50.0, 999_999);
        assert_eq!(m.average(), Some(10_000.0));
    }

    fn release(phase: ReleasePhase, done: u64, total: u64) -> ReleaseProgress {
        ReleaseProgress {
            phase,
            done,
            total,
            bytes_done: 16_100_000_000,
            bytes_total: 74_700_000_000,
            started_unix: 900_000,
            updated_unix: 1_000_000,
            deleted: done,
            failed: 0,
            days: 30,
            per_sec: Some((total - done) as f64 / (14.0 * 60.0)),
            ..ReleaseProgress::new(30, 0)
        }
    }

    #[test]
    fn in_english() {
        con_idioma(Idioma::En, || {
            let p = release(ReleasePhase::Deleting, 2_350, 11_029);
            let v = release_view(&p, 1_000_005).unwrap();
            assert_eq!((v.title.as_str(), v.subtitle.as_str()), ("Freeing up iCloud space", "Deleting from iCloud…"));
            assert_eq!(v.line, "2,350 / 11,029 · 21 % · 16.1 of 74.7 GB · ~14 min");
            assert_eq!(ago(3 * 3600), "3 h ago");
            let e = UiState::with_progress(Phase::Idle, &progress(10, 10, 10, 10));
            assert_eq!(view(&e, Measurements::default(), 1000).title, "Your photos are safe");
        });
    }

    #[test]
    fn byte_formats_with_decimal() {
        con_idioma(Idioma::Es, || {
            assert_eq!(bytes_pair_dec(16_100_000_000, 74_700_000_000), "16,1 de 74,7 GB");
            assert_eq!(bytes_pair_dec(16_100_000_000, 174_700_000_000), "16 de 175 GB");
            assert_eq!(bytes_dec(74_700_000_000), "74,7 GB");
            assert_eq!(bytes_dec(1_260_000_000_000), "1,3 TB");
            assert_eq!(bytes_dec(512), "512 B");
        });
    }

    #[test]
    fn release_deleting_with_bar_and_time() {
        con_idioma(Idioma::Es, || {
            let p = release(ReleasePhase::Deleting, 2_350, 11_029);
            let v = release_view(&p, 1_000_005).unwrap();
            assert_eq!((v.title.as_str(), v.subtitle.as_str()), ("Liberando espacio en iCloud", "Borrando de iCloud…"));
            assert_eq!(v.line, "2.350 / 11.029 · 21 % · 16,1 de 74,7 GB · ~14 min");
            assert_eq!(v.line2, "Van a «Eliminado recientemente» en iCloud · tus copias del PC no se tocan");
            assert_eq!(v.tone, ReleaseTone::Active);
            assert!((v.fraction.unwrap() - 2350.0 / 11029.0).abs() < 1e-9);
            assert_eq!(release_tray_text(&p, 1_000_005).unwrap(), "Liberando iCloud: 2.350 de 11.029 borrados (21 %) · ~14 min");
            let with_failures = ReleaseProgress { failed: 12, ..p.clone() };
            assert_eq!(release_view(&with_failures, 1_000_005).unwrap().line2, "12 no se pudieron borrar · se reintentarán");
            // No news for over 2 min: interrupted, and tooltip stops mentioning it.
            let v = release_view(&p, 1_000_000 + 600).unwrap();
            assert_eq!((v.title.as_str(), v.subtitle.as_str()), ("La liberación quedó a medias", "Última actualización hace 10 min; estado sin confirmar"));
            assert_eq!((v.line.as_str(), v.tone), ("Borrados 2.350 de 11.029 · 16,1 GB", ReleaseTone::Problem));
            assert_eq!(release_tray_text(&p, 1_000_000 + 600), None);
            // Apple asked to wait: countdown and no remaining time.
            let wait = ReleaseProgress { wait_until: Some(1_000_005 + 150), ..p.clone() };
            let v = release_view(&wait, 1_000_005).unwrap();
            assert_eq!((v.subtitle.as_str(), v.line.as_str()), ("Apple pidió una pausa · seguimos en ~3 min", "2.350 / 11.029 · 21 % · 16,1 de 74,7 GB"));
            assert_eq!(release_tray_text(&wait, 1_000_005).unwrap(), "Liberando iCloud: Apple pidió esperar (2.350 de 11.029)");
            // Paused: no remaining time.
            let paused = ReleaseProgress { paused: true, ..p.clone() };
            let v = release_view(&paused, 1_000_005).unwrap();
            assert_eq!((v.subtitle.as_str(), v.line.as_str()), ("En pausa", "2.350 / 11.029 · 21 % · 16,1 de 74,7 GB"));
            // Cancelled after a few batches.
            let c = ReleaseProgress { phase: ReleasePhase::Finished, cancelled: true, ..p };
            let v = release_view(&c, 1_000_060).unwrap();
            assert_eq!((v.title.as_str(), v.line.as_str()), ("Liberación cancelada", "Liberados 16,1 GB (2.350 de 11.029 elementos)"));
        });
    }

    #[test]
    fn release_earlier_phases() {
        con_idioma(Idioma::Es, || {
            let mut p = release(ReleasePhase::Listing, 3_225, 19_570);
            p.per_sec = None;
            let v = release_view(&p, 1_000_000).unwrap();
            assert_eq!((v.subtitle.as_str(), v.line.as_str()), ("Consultando iCloud…", "3.225 de ~19.570 elementos"));
            assert_eq!(v.line2, "Se conservan los últimos 30 días y la Fototeca Compartida");
            p.total = 0;
            let v = release_view(&p, 1_000_000).unwrap();
            assert_eq!((v.fraction, v.line.as_str()), (None, "3.225 elementos vistos"));
            assert_eq!(release_tray_text(&p, 1_000_000).unwrap(), "Liberando iCloud: consultando… (3.225 vistos)");
            let p = ReleaseProgress { per_sec: None, ..release(ReleasePhase::Reverifying, 100, 400) };
            let v = release_view(&p, 1_000_000).unwrap();
            assert_eq!((v.subtitle.as_str(), v.line.as_str()), ("Comprobando tus copias en el PC…", "100 / 400 · 25 % · 16,1 de 74,7 GB"));
            let p = release(ReleasePhase::Confirming, 0, 11_029);
            let v = release_view(&p, 1_000_000).unwrap();
            assert_eq!((v.subtitle.as_str(), v.line.as_str()), ("Esperando tu confirmación…", "Listos para borrar: 11.029 elementos · 74,7 GB"));
            assert_eq!(release_view(&p, 1_000_000 + 600), None, "window closed without confirming");
        });
    }

    #[test]
    fn release_final_summary_one_day() {
        con_idioma(Idioma::Es, || {
            let mut p = release(ReleasePhase::Finished, 11_029, 11_029);
            p.bytes_done = 74_700_000_000;
            p.per_sec = None;
            let v = release_view(&p, 1_000_000 + 5 * 60).unwrap();
            assert_eq!((v.title.as_str(), v.subtitle.as_str()), ("¡Listo! Espacio liberado en iCloud", "Terminado hace 5 min"));
            assert_eq!(v.line, "Liberados 74,7 GB (11.029 elementos)");
            assert_eq!(v.line2, "Vacía «Eliminado recientemente» en el iPhone para recuperar el espacio ya");
            assert_eq!((v.fraction, v.tone), (Some(1.0), ReleaseTone::Done));
            assert_eq!(release_tray_text(&p, 1_000_000 + 5 * 60), None);
            p.failed = 3;
            assert_eq!(release_view(&p, 1_000_000 + 5 * 60).unwrap().subtitle, "Terminado hace 5 min · 3 no se pudieron borrar");
            assert_eq!(release_view(&p, 1_000_000 + 24 * 3600), None);
            let f = ReleaseProgress { phase: ReleasePhase::Failed, deleted: 0, error: Some("sesión caducada".into()), ..p };
            let v = release_view(&f, 1_000_000 + 60).unwrap();
            assert_eq!((v.subtitle.as_str(), v.line.as_str()), ("Falló hace 1 min: sesión caducada", "Sin eliminaciones confirmadas"));
        });
    }
}
