//! State displayed by the tray icon: menu/tooltip text and color.
use crate::registry::Progress;

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Idle,
    Listing { seen: usize },
    Copying { done: usize, total: usize },
    Verifying { done: usize, total: usize },
    /// Copying to the second disk or NAS.
    Mirroring { done: usize, total: usize },
    Paused,
    SessionExpired,
    NoSpace,
    DestMissing,
    NoDest,
    Error(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiState {
    pub phase: Phase,
    pub verified: u64,
    pub total: u64,
    pub detail: Detail,
}

/// Extra data for the progress panel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Detail {
    pub verified_bytes: u64,
    pub total_bytes: u64,
    pub with_error: u64,
    /// End timestamp of the last complete iCloud listing (unix).
    pub last_listing: Option<i64>,
    /// File currently being copied.
    pub current: Option<String>,
    /// Work in the current round (since listing finished).
    pub round: Option<Round>,
    /// When the next round is scheduled (unix), if known.
    pub next_round: Option<i64>,
    /// The ongoing listing is requesting fresh links (previous ones expired).
    pub refreshing_links: bool,
    /// Verified bytes across the entire library plus bytes currently streaming in flight.
    pub in_flight_bytes: u64,
    /// While listing: how many items the previous complete listing returned.
    pub expected_listing: Option<u64>,
}

/// What the current round has to copy, to measure its progress separately from the total.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Round {
    pub files: u64,
    pub bytes: u64,
    /// Verified bytes across the entire photo library when copying started.
    pub base_bytes: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiEvent {
    State(UiState),
    Notice {
        title: String,
        text: String,
    },
    /// For the free-up-space wizard.
    Release(crate::tray::wizard::ReleaseEvent),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Gray,
    Blue,
    Orange,
    Red,
}

pub use crate::i18n::miles;
use crate::i18n::{t, tf, T};

impl UiState {
    pub fn no_data(phase: Phase) -> UiState {
        UiState {
            phase,
            verified: 0,
            total: 0,
            detail: Detail::default(),
        }
    }

    pub fn with_progress(phase: Phase, p: &Progress) -> UiState {
        UiState {
            phase,
            verified: p.verified,
            total: p.parts,
            detail: Detail {
                verified_bytes: p.verified_bytes,
                total_bytes: p.total_bytes,
                with_error: p.with_error,
                last_listing: p.last_listing,
                current: None,
                round: None,
                next_round: None,
                refreshing_links: false,
                in_flight_bytes: 0,
                expected_listing: None,
            },
        }
    }

    /// Recomputes totals from a fresh registry read (without touching phase or round).
    pub fn update_progress(&mut self, p: &Progress) {
        self.verified = p.verified;
        self.total = p.parts;
        let d = &mut self.detail;
        d.verified_bytes = p.verified_bytes;
        d.total_bytes = p.total_bytes;
        d.with_error = p.with_error;
        d.last_listing = p.last_listing;
    }

    /// A round is running (listing, copying, or verifying).
    pub fn working(&self) -> bool {
        matches!(
            self.phase,
            Phase::Listing { .. } | Phase::Copying { .. } | Phase::Verifying { .. } | Phase::Mirroring { .. }
        )
    }

    /// Percentage copied and verified (by bytes if known; otherwise by files).
    pub fn percent(&self) -> Option<u64> {
        let d = &self.detail;
        percent_ratio(d.verified_bytes, d.total_bytes)
            .or_else(|| percent_ratio(self.verified, self.total))
    }

    fn progress_text(&self) -> String {
        if self.total == 0 {
            t(T::EstNada).into()
        } else {
            let pct = percent_ratio(self.verified, self.total).unwrap_or(0);
            tf(
                T::EstArchivos,
                &[
                    ("v", &miles(self.verified)),
                    ("t", &miles(self.total)),
                    ("p", &pct),
                ],
            )
        }
    }

    /// Short text (fits in the Windows tooltip, 127 chars).
    pub fn text(&self) -> String {
        let text = match &self.phase {
            Phase::Idle if self.total > 0 && self.verified == self.total => {
                tf(T::EstAlDia, &[("p", &self.progress_text())])
            }
            Phase::Idle => tf(T::EstEspera, &[("p", &self.progress_text())]),
            Phase::Listing { seen } if self.detail.refreshing_links => {
                tf(T::TitRenovandoN, &[("n", &miles(*seen as u64))])
            }
            Phase::Listing { seen } => tf(T::TitRevisandoN, &[("n", &miles(*seen as u64))]),
            Phase::Copying { done, total } => {
                let pct = self
                    .percent()
                    .map(|p| tf(T::EstDelTotal, &[("p", &p)]))
                    .unwrap_or_default();
                tf(
                    T::EstCopiando,
                    &[
                        ("h", &miles(*done as u64)),
                        ("t", &miles(*total as u64)),
                        ("pct", &pct),
                    ],
                )
            }
            Phase::Verifying { done, total } => tf(
                T::EstVerificando,
                &[("h", &miles(*done as u64)), ("t", &miles(*total as u64))],
            ),
            Phase::Mirroring { done, total } => tf(
                T::EstSegunda,
                &[("h", &miles(*done as u64)), ("t", &miles(*total as u64))],
            ),
            Phase::Paused => tf(T::EstPausa, &[("p", &self.progress_text())]),
            Phase::SessionExpired => t(T::EstSesion).into(),
            Phase::NoSpace => t(T::EstSinEspacio).into(),
            Phase::DestMissing => t(T::EstSinDestino).into(),
            Phase::NoDest => t(T::EstElige).into(),
            Phase::Error(m) => tf(T::EstError, &[("m", m)]),
        };
        text.chars().take(110).collect()
    }

    pub fn color(&self) -> Color {
        match self.phase {
            Phase::Listing { .. } | Phase::Copying { .. } | Phase::Verifying { .. } | Phase::Mirroring { .. } => Color::Blue,
            Phase::Idle | Phase::Paused => Color::Gray,
            Phase::SessionExpired | Phase::NoSpace | Phase::DestMissing | Phase::NoDest => {
                Color::Orange
            }
            Phase::Error(_) => Color::Red,
        }
    }
}

fn percent_ratio(done: u64, total: u64) -> Option<u64> {
    (total != 0).then(|| ((u128::from(done) * 100) / u128::from(total)).min(100) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{con_idioma, Idioma};

    #[test]
    fn percent_by_bytes_and_fallback_to_files() {
        let mut e = UiState::no_data(Phase::Idle);
        assert_eq!(e.percent(), None, "no data");
        e.verified = 1;
        e.total = 4;
        assert_eq!(e.percent(), Some(25), "by files");
        e.detail.verified_bytes = 3;
        e.detail.total_bytes = 4;
        assert_eq!(e.percent(), Some(75), "bytes take precedence if known");
        e.detail.total_bytes = 0;
        assert_eq!(
            e.percent(),
            Some(25),
            "bytes without total: falls back to files"
        );
    }

    #[test]
    fn thousands_formatting() {
        assert_eq!(miles(999), "999");
        assert_eq!(miles(12430), "12.430");
        assert_eq!(miles(1_000_000), "1.000.000");
    }

    #[test]
    fn percent_handles_large_values_without_overflow() {
        let mut e = UiState::no_data(Phase::Idle);
        e.detail.verified_bytes = u64::MAX - 1;
        e.detail.total_bytes = u64::MAX;
        assert_eq!(e.percent(), Some(99));
        e.verified = u64::MAX - 1;
        e.total = u64::MAX;
        assert_eq!(e.percent(), Some(99));
        e.detail.verified_bytes = u64::MAX;
        assert_eq!(e.percent(), Some(100));
    }

    #[test]
    fn texts_and_colors() {
        con_idioma(Idioma::Es, || {
            let up_to_date = UiState {
                phase: Phase::Idle,
                verified: 10,
                total: 10,
                detail: Detail::default(),
            };
            assert_eq!(up_to_date.text(), "Al día — 10 de 10 archivos (100%)");
            assert_eq!(up_to_date.color(), Color::Gray);
            let mut copying = UiState::no_data(Phase::Copying {
                done: 3,
                total: 1200,
            });
            assert_eq!(copying.text(), "Copiando 3 de 1.200…");
            copying.detail.total_bytes = 200;
            copying.detail.verified_bytes = 103;
            assert_eq!(copying.text(), "Copiando 3 de 1.200… · 51 % del total");
            assert_eq!(copying.color(), Color::Blue);
            assert_eq!(
                UiState::no_data(Phase::SessionExpired).color(),
                Color::Orange
            );
            assert_eq!(
                UiState::no_data(Phase::Error("x".into())).color(),
                Color::Red
            );
            let long = UiState::no_data(Phase::Error("x".repeat(500)));
            assert!(long.text().chars().count() <= 110);
        });
    }
}
