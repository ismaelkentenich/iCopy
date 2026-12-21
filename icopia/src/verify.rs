//! Verification: exact size + complete container structure + SHA-256 re-read from disk.
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::File;
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub enum VerifyError {
    NotFound,
    Size { expected: u64, actual: u64 },
    Structure(String),
    Read(String),
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VerifyError::NotFound => write!(f, "file does not exist"),
            VerifyError::Size { expected, actual } => write!(f, "size {actual} bytes, expected {expected}"),
            VerifyError::Structure(m) => write!(f, "incomplete or damaged file: {m}"),
            VerifyError::Read(m) => write!(f, "read error: {m}"),
        }
    }
}

fn read_err(e: std::io::Error) -> VerifyError {
    VerifyError::Read(e.to_string())
}

/// Returns the hex SHA-256 if the file passes all checks.
pub fn verify_file(path: &Path, expected_size: u64, extension: &str) -> Result<String, VerifyError> {
    let meta = std::fs::metadata(path).map_err(|_| VerifyError::NotFound)?;
    if meta.len() != expected_size {
        return Err(VerifyError::Size { expected: expected_size, actual: meta.len() });
    }
    let mut f = File::open(path).map_err(read_err)?;
    check_structure(&mut f, meta.len(), extension)?;
    f.seek(SeekFrom::Start(0)).map_err(read_err)?;
    sha256(&mut f)
}

/// Exact size + SHA-256, skipping structure check. Only for parts with atypical structure already
/// confirmed by double download (the original in iCloud is like that): its recorded SHA-256 is the reference.
pub fn verify_file_without_structure(path: &Path, expected_size: u64) -> Result<String, VerifyError> {
    let meta = std::fs::metadata(path).map_err(|_| VerifyError::NotFound)?;
    if meta.len() != expected_size {
        return Err(VerifyError::Size { expected: expected_size, actual: meta.len() });
    }
    sha256(&mut File::open(path).map_err(read_err)?)
}

/// Re-verification of an already verified part: atypical-structure ones (confirmed by double
/// download) are checked only by size and SHA-256; the rest get full structural checks.
pub fn reverify(path: &Path, expected_size: u64, extension: &str, atypical_structure: bool) -> Result<String, VerifyError> {
    if atypical_structure {
        verify_file_without_structure(path, expected_size)
    } else {
        verify_file(path, expected_size, extension)
    }
}

fn sha256(f: &mut File) -> Result<String, VerifyError> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(read_err)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn check_structure<R: Read + Seek>(f: &mut R, len: u64, extension: &str) -> Result<(), VerifyError> {
    match extension.to_ascii_uppercase().as_str() {
        "JPG" | "JPEG" => jpeg(f, len),
        "PNG" => png(f, len),
        "HEIC" | "HEIF" | "MOV" | "MP4" | "M4V" | "AVIF" | "3GP" => isobmff(f, len),
        _ => Ok(()),
    }
}

fn read_at<R: Read + Seek>(f: &mut R, pos: u64, n: usize) -> Result<Vec<u8>, VerifyError> {
    f.seek(SeekFrom::Start(pos)).map_err(read_err)?;
    let mut v = vec![0u8; n];
    f.read_exact(&mut v).map_err(read_err)?;
    Ok(v)
}

fn next_byte<B: std::io::BufRead>(r: &mut B) -> Result<Option<u8>, VerifyError> {
    let b = r.fill_buf().map_err(read_err)?.first().copied();
    if b.is_some() {
        r.consume(1);
    }
    Ok(b)
}

/// Walks JPEG structure by segments up to EOI (FF D9). Trailing bytes after EOI are allowed
/// (Android/Samsung motion photos append an MP4 after EOI). Streams with a buffer.
fn jpeg<R: Read + Seek>(f: &mut R, _len: u64) -> Result<(), VerifyError> {
    const TRUNCATED: &str = "JPEG truncated before end marker";
    f.seek(SeekFrom::Start(0)).map_err(read_err)?;
    let mut r = std::io::BufReader::with_capacity(1 << 16, f);
    let truncated = || VerifyError::Structure(TRUNCATED.into());
    if next_byte(&mut r)? != Some(0xFF) || next_byte(&mut r)? != Some(0xD8) {
        return Err(VerifyError::Structure("does not start like JPEG".into()));
    }
    // Pending marker already read (after an entropy scan) or None.
    let mut pending: Option<u8> = None;
    loop {
        let m = match pending.take() {
            Some(m) => m,
            None => {
                if next_byte(&mut r)?.ok_or_else(truncated)? != 0xFF {
                    return Err(VerifyError::Structure("JPEG: expected a marker".into()));
                }
                let mut m = next_byte(&mut r)?.ok_or_else(truncated)?;
                while m == 0xFF {
                    m = next_byte(&mut r)?.ok_or_else(truncated)?;
                }
                m
            }
        };
        match m {
            0xD9 => return Ok(()),
            0x00 => return Err(VerifyError::Structure("JPEG: invalid marker".into())),
            0x01 | 0xD0..=0xD8 => {}
            _ => {
                let hi = next_byte(&mut r)?.ok_or_else(truncated)?;
                let lo = next_byte(&mut r)?.ok_or_else(truncated)?;
                let l = u16::from_be_bytes([hi, lo]) as usize;
                if l < 2 {
                    return Err(VerifyError::Structure("JPEG: invalid segment length".into()));
                }
                // Skip segment payload without buffering it into memory.
                let mut rem = l - 2;
                while rem > 0 {
                    let n = {
                        let b = r.fill_buf().map_err(read_err)?;
                        if b.is_empty() {
                            return Err(truncated());
                        }
                        b.len().min(rem)
                    };
                    r.consume(n);
                    rem -= n;
                }
                if m == 0xDA {
                    // Entropy-coded data: FF 00 and RSTn continue; any other marker resumes parsing.
                    loop {
                        let b = {
                            let buf = r.fill_buf().map_err(read_err)?;
                            if buf.is_empty() {
                                return Err(truncated());
                            }
                            match buf.iter().position(|&x| x == 0xFF) {
                                Some(i) => {
                                    r.consume(i + 1);
                                    None
                                }
                                None => Some(buf.len()),
                            }
                        };
                        if let Some(n) = b {
                            r.consume(n);
                            continue;
                        }
                        let mut s = next_byte(&mut r)?.ok_or_else(truncated)?;
                        while s == 0xFF {
                            s = next_byte(&mut r)?.ok_or_else(truncated)?;
                        }
                        if s == 0x00 || (0xD0..=0xD7).contains(&s) {
                            continue;
                        }
                        pending = Some(s);
                        break;
                    }
                }
            }
        }
    }
}

fn png<R: Read + Seek>(f: &mut R, len: u64) -> Result<(), VerifyError> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    const IEND: [u8; 12] = [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82];
    if len < 20 || read_at(f, 0, 8)? != SIG {
        return Err(VerifyError::Structure("does not start like PNG".into()));
    }
    if read_at(f, len - 12, 12)? != IEND {
        return Err(VerifyError::Structure("PNG missing final IEND chunk".into()));
    }
    Ok(())
}

fn isobmff<R: Read + Seek>(f: &mut R, len: u64) -> Result<(), VerifyError> {
    let mut pos = 0u64;
    let mut first = true;
    while pos < len {
        if len - pos < 8 {
            return Err(VerifyError::Structure(format!("truncated box at byte {pos}")));
        }
        let h = read_at(f, pos, 8)?;
        let size32 = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
        let kind = &h[4..8];
        if !kind.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
            return Err(VerifyError::Structure(format!("invalid box type at byte {pos}")));
        }
        if first && !matches!(kind, b"ftyp" | b"wide" | b"free" | b"skip" | b"mdat" | b"moov" | b"pnot") {
            return Err(VerifyError::Structure("does not start like HEIC/MOV/MP4".into()));
        }
        first = false;
        let size = match size32 {
            0 => len - pos,
            1 => {
                if len - pos < 16 {
                    return Err(VerifyError::Structure(format!("truncated large box at byte {pos}")));
                }
                let g = read_at(f, pos + 8, 8)?;
                u64::from_be_bytes([g[0], g[1], g[2], g[3], g[4], g[5], g[6], g[7]])
            }
            n => n as u64,
        };
        if size < 8 {
            return Err(VerifyError::Structure(format!("invalid box size at byte {pos}")));
        }
        pos = pos.checked_add(size).ok_or_else(|| VerifyError::Structure("box size overflow".into()))?;
    }
    if pos != len {
        return Err(VerifyError::Structure(format!("file is truncated: last box ends at {pos} and file length is {len}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn box_bytes(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = ((8 + payload.len()) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(payload);
        v
    }

    fn heic() -> Vec<u8> {
        let mut v = box_bytes(b"ftyp", b"heic\0\0\0\0mif1heic");
        v.extend(box_bytes(b"mdat", &[7u8; 100]));
        v
    }

    fn check(data: &[u8], ext: &str) -> Result<(), VerifyError> {
        check_structure(&mut Cursor::new(data), data.len() as u64, ext)
    }

    #[test]
    fn isobmff_complete_and_truncated() {
        let v = heic();
        assert_eq!(check(&v, "HEIC"), Ok(()));
        assert!(matches!(check(&v[..v.len() - 10], "HEIC"), Err(VerifyError::Structure(_))));
        assert!(matches!(check(&v[..5], "MOV"), Err(VerifyError::Structure(_))));
    }

    #[test]
    fn isobmff_zero_size_box_reaches_end() {
        let mut v = box_bytes(b"ftyp", b"qt  \0\0\0\0");
        v.extend_from_slice(&0u32.to_be_bytes());
        v.extend_from_slice(b"mdat");
        v.extend_from_slice(&[1u8; 50]);
        assert_eq!(check(&v, "MOV"), Ok(()));
    }

    #[test]
    fn jpeg_and_png() {
        let jpg = jpeg_base();
        assert_eq!(check(&jpg, "jpg"), Ok(()));
        assert!(check(&jpg[..jpg.len() - 3], "JPEG").is_err());
        assert!(check(b"not a jpeg", "JPG").is_err());
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
        png.extend_from_slice(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]);
        assert_eq!(check(&png, "PNG"), Ok(()));
        assert!(check(&png[..png.len() - 1], "PNG").is_err());
    }

    fn seg(m: u8, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![0xFF, m];
        v.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        v.extend_from_slice(payload);
        v
    }

    /// Synthetic JPEG: SOI, APP0, DQT, SOF, DHT, SOS + entropy (with FF 00 and RST) + EOI.
    fn jpeg_base() -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8];
        v.extend(seg(0xE0, b"JFIF   "));
        v.extend(seg(0xDB, &[0u8; 65]));
        v.extend(seg(0xC0, &[8, 0, 8, 0, 8, 1, 1, 0x11, 0]));
        v.extend(seg(0xC4, &[0u8; 20]));
        v.extend(seg(0xDA, &[1, 1, 0, 0, 63, 0]));
        v.extend_from_slice(&[1, 2, 0xFF, 0x00, 3, 0xFF, 0xD0, 4, 0xFF, 0xFF, 0x00, 5]);
        v.extend_from_slice(&[0xFF, 0xD9]);
        v
    }

    fn jpeg_progressive() -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8];
        v.extend(seg(0xC2, &[8, 0, 8, 0, 8, 1, 1, 0x11, 0]));
        for _ in 0..3 {
            v.extend(seg(0xC4, &[0u8; 20]));
            v.extend(seg(0xDA, &[1, 1, 0, 0, 0, 0]));
            v.extend_from_slice(&[9, 8, 0xFF, 0x00, 7]);
        }
        v.extend_from_slice(&[0xFF, 0xD9]);
        v
    }

    fn is_structure(r: Result<(), VerifyError>) -> bool {
        matches!(r, Err(VerifyError::Structure(_)))
    }

    #[test]
    fn synthetic_baseline_and_progressive_jpeg() {
        assert_eq!(check(&jpeg_base(), "JPG"), Ok(()));
        assert_eq!(check(&jpeg_progressive(), "JPG"), Ok(()));
    }

    #[test]
    fn jpeg_with_trailing_data_after_eoi_motion_photo() {
        let mut v = jpeg_base();
        v.extend(box_bytes(b"ftyp", b"mp42    mp42"));
        v.extend(vec![0xAB; 2 << 20]);
        assert_eq!(check(&v, "jpg"), Ok(()));
    }

    #[test]
    fn jpeg_truncated_in_entropy_or_segment_fails() {
        let v = jpeg_base();
        assert!(is_structure(check(&v[..v.len() - 2], "JPG")), "missing EOI");
        assert!(is_structure(check(&v[..v.len() - 1], "JPG")), "dangling FF");
        assert!(is_structure(check(&v[..30], "JPG")), "mid-segment");
        assert!(is_structure(check(&[0xFF, 0xD8, 0xFF], "JPG")));
        let p = jpeg_progressive();
        assert!(is_structure(check(&p[..p.len() - 2], "JPG")));
    }

    #[test]
    fn jpeg_exif_thumbnail_eoi_does_not_count() {
        let mut thumb = jpeg_base();
        thumb.truncate(thumb.len());
        let mut v = vec![0xFF, 0xD8];
        v.extend(seg(0xE1, &[b"Exif  ".as_slice(), &thumb].concat()));
        v.extend(seg(0xC0, &[8, 0, 8, 0, 8, 1, 1, 0x11, 0]));
        v.extend(seg(0xDA, &[1, 1, 0, 0, 63, 0]));
        v.extend_from_slice(&[1, 2, 3]);
        assert!(is_structure(check(&v, "JPG")), "main image truncated");
        v.extend_from_slice(&[0xFF, 0xD9]);
        assert_eq!(check(&v, "JPG"), Ok(()));
    }

    #[test]
    fn real_pillow_baseline_and_progressive_jpeg() {
        for (name, data) in [
            ("base", &include_bytes!("../tests/datos/base.jpg")[..]),
            ("prog", &include_bytes!("../tests/datos/prog.jpg")[..]),
        ] {
            assert_eq!(check(data, "JPG"), Ok(()), "{name}");
            let mut with_tail = data.to_vec();
            with_tail.extend(vec![0x55; 3 << 20]);
            assert_eq!(check(&with_tail, "JPG"), Ok(()), "{name} + tail");
            assert!(is_structure(check(&data[..data.len() - 2], "JPG")), "{name} missing EOI");
            assert!(is_structure(check(&data[..data.len() / 2], "JPG")), "{name} half");
        }
    }

    #[test]
    fn other_extensions_size_only() {
        assert_eq!(check(b"anything", "DNG"), Ok(()));
    }

    #[test]
    fn verify_file_returns_sha256() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path().join("a.txt");
        std::fs::write(&r, b"abc").unwrap();
        assert_eq!(
            verify_file(&r, 3, "TXT").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(verify_file(&r, 4, "TXT"), Err(VerifyError::Size { expected: 4, actual: 3 }));
        assert_eq!(verify_file(&d.path().join("no"), 3, "TXT"), Err(VerifyError::NotFound));
    }
}
