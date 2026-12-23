//! Exports a safe, sanitized diagnostic `.zip` bundle (app log, bridge log, and summary)
//! without external crates and without ever including session cookies, tokens, or passwords.
use crate::config::{self, Config};
use crate::logger;
use crate::registry::Registry;
use std::io::Write;
use std::path::{Path, PathBuf};

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Writes an uncompressed (STORE) standard ZIP archive containing `(filename, bytes)` entries.
pub fn write_zip(path: &Path, entries: &[(&str, &[u8])]) -> std::io::Result<()> {
    let mut f = std::fs::File::create(path)?;
    let mut central: Vec<u8> = Vec::new();
    let mut offset: u32 = 0;

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let size = data.len() as u32;
        let name_len = name_bytes.len() as u16;

        // Local file header (30 bytes + name + data)
        let mut lh = Vec::with_capacity(30 + name_bytes.len());
        lh.extend_from_slice(&0x0403_4B50u32.to_le_bytes()); // signature
        lh.extend_from_slice(&20u16.to_le_bytes()); // version needed
        lh.extend_from_slice(&0u16.to_le_bytes()); // flags
        lh.extend_from_slice(&0u16.to_le_bytes()); // method = STORE
        lh.extend_from_slice(&0u16.to_le_bytes()); // mod time
        lh.extend_from_slice(&0u16.to_le_bytes()); // mod date
        lh.extend_from_slice(&crc.to_le_bytes());
        lh.extend_from_slice(&size.to_le_bytes());
        lh.extend_from_slice(&size.to_le_bytes());
        lh.extend_from_slice(&name_len.to_le_bytes());
        lh.extend_from_slice(&0u16.to_le_bytes()); // extra len
        lh.extend_from_slice(name_bytes);
        f.write_all(&lh)?;
        f.write_all(data)?;

        // Central directory header (46 bytes + name)
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes()); // flags
        central.extend_from_slice(&0u16.to_le_bytes()); // method = STORE
        central.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central.extend_from_slice(&0u16.to_le_bytes()); // mod date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);

        offset = offset.saturating_add(lh.len() as u32).saturating_add(size);
    }

    let cd_size = central.len() as u32;
    let cd_offset = offset;
    let count = entries.len() as u16;
    f.write_all(&central)?;

    // End of central directory record (22 bytes)
    let mut eocd = Vec::with_capacity(22);
    eocd.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&cd_size.to_le_bytes());
    eocd.extend_from_slice(&cd_offset.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    f.write_all(&eocd)?;
    Ok(())
}

/// Builds a diagnostic bundle in `out_dir` (e.g. `%APPDATA%\icopia\icopia-diag-YYYYMMDD-HHMMSS.zip`).
pub fn export_bundle(out_dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(out_dir)?;
    let cfg = Config::current();
    let mut summary = format!(
        "iCopy v{}\nOS: {} ({})\nauto_check: {}\ninterval_hours: {}\nauto_save: {}\nconcurrency: {}\nmedia_filter: {:?}\nmin_free_gb: {}\nquiet_hours: {:?}\nverify_interval_days: {}\nfree_alert_gb: {}\nnotify_mode: {:?}\ndomain: {:?}\nsync_all_accounts: {}\naccounts_count: {}\nbackup_hidden: {}\nfree_hidden: {}\nbackup_periods_set: {}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg.auto_check,
        cfg.interval_hours,
        cfg.auto_save,
        cfg.concurrency,
        cfg.media_filter,
        cfg.min_free_gb,
        cfg.quiet_hours,
        cfg.verify_interval_days,
        cfg.free_alert_gb,
        cfg.notify_mode,
        cfg.domain,
        cfg.sync_all_accounts,
        cfg.all_accounts().len(),
        cfg.backup_hidden,
        cfg.free_hidden,
        cfg.effective_backup_periods().is_some(),
    );

    let mut app_log_bytes = Vec::new();
    if let Some(dest) = cfg.account_dest() {
        let data_dir = dest.join(".icopia");
        let db = data_dir.join("registro.db");
        if db.exists() {
            if let Ok(reg) = Registry::open_readonly(&db) {
                if let Ok(s) = reg.summary() {
                    summary.push_str(&format!(
                        "\nRegistry summary:\nassets: {} (complete: {})\nparts: {} (verified: {}, pending: {}, errors: {}, deleted_icloud: {})\nbytes: {} / {}\n",
                        s.assets, s.complete_assets, s.parts, s.verified, s.pending, s.with_error, s.deleted_icloud, s.verified_bytes, s.total_bytes
                    ));
                }
            }
        }
        app_log_bytes = logger::read_recent(&data_dir, 1500, false).join("\n").into_bytes();
    }

    let bridge_log_bytes = {
        let p = config::bridge_log();
        if p.exists() {
            logger::read_tail(&p, 1500).join("\n").into_bytes()
        } else {
            Vec::new()
        }
    };

    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let zip_path = out_dir.join(format!("icopia-diag-{stamp}.zip"));
    let mut entries: Vec<(&str, &[u8])> = vec![("summary.txt", summary.as_bytes())];
    if !app_log_bytes.is_empty() {
        entries.push(("icopia-latest.log", &app_log_bytes));
    }
    if !bridge_log_bytes.is_empty() {
        entries.push(("puente.log", &bridge_log_bytes));
    }
    let crashes = logger::read_tail(&config::crash_log(), 300).join("\n").into_bytes();
    if !crashes.is_empty() {
        entries.push(("fallos.log", &crashes));
    }
    write_zip(&zip_path, &entries)?;
    Ok(zip_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_zip_produces_valid_pkzip_structure() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("diag.zip");
        write_zip(&p, &[("summary.txt", b"hello iCopy\n"), ("app.log", b"INFO ok\n")]).unwrap();
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        assert!(bytes.windows(4).any(|w| w == b"PK\x01\x02"));
        assert!(bytes.windows(4).any(|w| w == b"PK\x05\x06"));
        assert!(bytes.windows(11).any(|w| w == b"hello iCopy"));
    }
}
