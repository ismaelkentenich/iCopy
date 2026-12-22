//! Inter, the UI typeface, embedded in the binary and private to this process: nothing is installed
//! on the user's PC. License: SIL OFL 1.1 (`assets/fonts/OFL.txt`).
use std::sync::OnceLock;
use windows_sys::Win32::Graphics::Gdi::AddFontMemResourceEx;

const REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");

/// Name inside the embedded files, so an Inter installed by the user is never picked up instead.
const EMBEDDED: &str = "Inter iCopy";
pub const FALLBACK: &str = "Segoe UI";

/// UI font family; registers it the first time. Segoe UI if Windows rejects the embedded files.
pub fn family() -> &'static str {
    static FAMILY: OnceLock<&'static str> = OnceLock::new();
    FAMILY.get_or_init(|| {
        let ok = [REGULAR, SEMIBOLD].into_iter().all(|data| {
            let mut added = 0u32;
            let handle = unsafe {
                AddFontMemResourceEx(data.as_ptr().cast(), data.len() as u32, std::ptr::null(), std::ptr::addr_of_mut!(added))
            };
            !handle.is_null() && added > 0
        });
        if ok {
            EMBEDDED
        } else {
            FALLBACK
        }
    })
}

/// Whether the embedded files can draw `s` (Latin text, common punctuation, arrows). Anything else, such
/// as a folder name in Japanese, is drawn with [`FALLBACK`], which Windows links to other scripts.
pub fn covers(s: &str) -> bool {
    s.is_ascii()
        || s.chars().all(|c| {
            matches!(c,
                ' '..='~' | '\u{a0}'..='\u{24f}' | '\u{2010}'..='\u{2027}' | '\u{202f}'..='\u{2030}'
                | '\u{2039}' | '\u{203a}' | '\u{20ac}' | '\u{2122}' | '\u{2190}'..='\u{2199}'
                | '\u{2212}' | '\u{25cf}')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_font_loads_and_covers_every_ui_text() {
        use crate::i18n::{Idioma, T};
        assert_eq!(family(), EMBEDDED);
        for i in [Idioma::Es, Idioma::En, Idioma::Pt] {
            for &k in T::TODAS {
                let s = k.en(i).replace('\n', " ");
                assert!(covers(&s), "{k:?} {i:?}: {s}");
            }
        }
        assert!(!covers("写真"));
        assert!(!covers("Фото"));
    }
}
