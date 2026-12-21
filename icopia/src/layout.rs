//! Where each file goes: <dest>\YYYY\YYYY-MM\<name>.
use crate::model::PartKind;
use chrono::{DateTime, Datelike, FixedOffset};
use std::path::{Path, PathBuf};

pub fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect();
    let s = s.trim().trim_end_matches('.').trim().to_string();
    if s.is_empty() { "unnamed".to_string() } else { s }
}

pub fn parse_date(text: &str) -> anyhow::Result<DateTime<FixedOffset>> {
    Ok(DateTime::parse_from_rfc3339(text)?)
}

/// On-disk path from a registry relative path. The registry always stores `\` (stable format,
/// same disk works on Windows and macOS); here we split by components so macOS creates folders
/// instead of a file with backslashes in its name. Components never contain `\` or `/` (`sanitize` replaces them).
pub fn on_disk(dest: &Path, rel: &str) -> PathBuf {
    rel.split('\\').filter(|c| !c.is_empty()).fold(dest.to_path_buf(), |p, c| p.join(c))
}

pub fn relative_folder(f: &DateTime<FixedOffset>) -> String {
    format!("{:04}\\{:04}-{:02}", f.year(), f.year(), f.month())
}

pub fn month_key(f: &DateTime<FixedOffset>) -> String {
    format!("{:04}-{:02}", f.year(), f.month())
}

pub fn id_suffix(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_alphanumeric()).take(6).collect::<String>().to_lowercase()
}

pub fn part_filename(base_name: &str, kind: PartKind, extension: &str, suffix: Option<&str>) -> String {
    let base = sanitize(base_name);
    let base = match suffix {
        Some(s) => format!("{base} ({s})"),
        None => base,
    };
    let ext = sanitize(extension).to_uppercase();
    match kind {
        PartKind::Edited => format!("{base} (edited).{ext}"),
        PartKind::Alternative => format!("{base} (alternative).{ext}"),
        _ => format!("{base}.{ext}"),
    }
}

/// Free relative path for a part. `taken(lowercase_key)` reports whether it already exists.
pub fn choose_path(
    base_name: &str,
    id: &str,
    date_txt: &str,
    kind: PartKind,
    extension: &str,
    taken: &mut dyn FnMut(&str) -> bool,
) -> anyhow::Result<String> {
    let folder = relative_folder(&parse_date(date_txt)?);
    let simple = format!("{folder}\\{}", part_filename(base_name, kind, extension, None));
    if !taken(&simple.to_lowercase()) {
        return Ok(simple);
    }
    let suffix = id_suffix(id);
    let with_suffix = format!("{folder}\\{}", part_filename(base_name, kind, extension, Some(&suffix)));
    if !taken(&with_suffix.to_lowercase()) {
        return Ok(with_suffix);
    }
    for n in 2..1000 {
        let s = format!("{suffix}-{n}");
        let c = format!("{folder}\\{}", part_filename(base_name, kind, extension, Some(&s)));
        if !taken(&c.to_lowercase()) {
            return Ok(c);
        }
    }
    anyhow::bail!("cannot find a free filename for {base_name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_disk_splits_by_components() {
        let base = Path::new("base");
        let p = on_disk(base, r"2026\2026-08\IMG_0001.HEIC");
        let comps: Vec<_> = p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        assert_eq!(comps, ["base", "2026", "2026-08", "IMG_0001.HEIC"]);
        assert_eq!(p, base.join("2026").join("2026-08").join("IMG_0001.HEIC"));
    }

    #[test]
    fn sanitizes_forbidden_characters() {
        assert_eq!(sanitize(r#"a<b>c:d"e/f\g|h?i*j"#), "a_b_c_d_e_f_g_h_i_j");
        assert_eq!(sanitize("  photo. "), "photo");
        assert_eq!(sanitize(""), "unnamed");
    }

    #[test]
    fn folder_uses_local_offset_time() {
        // 2026-09-01 02:00 UTC is August 31 in -04:00
        let f = parse_date("2026-08-31T22:00:00-04:00").unwrap();
        assert_eq!(relative_folder(&f), r"2026\2026-08");
        assert_eq!(month_key(&f), "2026-08");
    }

    #[test]
    fn part_filenames() {
        assert_eq!(part_filename("IMG_1", PartKind::Original, "heic", None), "IMG_1.HEIC");
        assert_eq!(part_filename("IMG_1", PartKind::Live, "MOV", None), "IMG_1.MOV");
        assert_eq!(part_filename("IMG_1", PartKind::Edited, "JPG", None), "IMG_1 (edited).JPG");
        assert_eq!(part_filename("IMG_1", PartKind::Alternative, "DNG", None), "IMG_1 (alternative).DNG");
        assert_eq!(part_filename("IMG_1", PartKind::Original, "JPG", Some("ab12cd")), "IMG_1 (ab12cd).JPG");
    }

    #[test]
    fn suffix_alphanumeric_only() {
        assert_eq!(id_suffix("Ab+/C-d9xyz"), "abcd9x");
    }

    #[test]
    fn chooses_path_and_avoids_collisions() {
        let f = "2026-08-10T19:37:18-04:00";
        let free = choose_path("IMG_1", "Zq9xyw12", f, PartKind::Original, "JPG", &mut |_| false).unwrap();
        assert_eq!(free, r"2026\2026-08\IMG_1.JPG");
        let taken = [r"2026\2026-08\img_1.jpg".to_string()];
        let other = choose_path("IMG_1", "Zq9xyw12", f, PartKind::Original, "JPG", &mut |c| taken.contains(&c.to_string())).unwrap();
        assert_eq!(other, r"2026\2026-08\IMG_1 (zq9xyw).JPG");
    }
}
