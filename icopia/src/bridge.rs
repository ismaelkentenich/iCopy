//! Client for the puente-icloud (Python) process: line-delimited JSON over stdin/stdout.
use crate::model::{IcloudAlbum, IcloudAsset};
use crate::source::{DeleteResult, IcloudSource, SourceError};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub struct Bridge {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

/// `ICOPIA_PUENTE` (path to .exe or .py; with .py uses `ICOPIA_PYTHON` or `python`)
/// or otherwise `puente-icloud.exe` next to the current executable.
pub fn bridge_command() -> anyhow::Result<Command> {
    if let Ok(path) = std::env::var("ICOPIA_PUENTE") {
        if path.to_lowercase().ends_with(".py") {
            // On macOS there is no `python`, only `python3`.
            let python = std::env::var("ICOPIA_PYTHON").unwrap_or_else(|_| if cfg!(windows) { "python" } else { "python3" }.into());
            let mut c = Command::new(python);
            c.arg("-I").arg(path);
            return Ok(c);
        }
        return Ok(Command::new(path));
    }
    let exe = std::env::current_exe()?;
    let sibling = exe.with_file_name(crate::platform::exe_name("puente-icloud"));
    anyhow::ensure!(sibling.exists(), "Cannot find {} next to {}", sibling.display(), exe.display());
    Ok(Command::new(sibling))
}

fn check(v: &Value) -> Result<(), SourceError> {
    if v["ok"].as_bool() == Some(true) {
        return Ok(());
    }
    let error = v["error"].as_str().unwrap_or("other").to_string();
    let detail = v["detail"].as_str().unwrap_or("").to_string();
    Err(match error.as_str() {
        "session_expired" => SourceError::SessionExpired,
        "credentials" | "invalid_code" => SourceError::Credentials(format!("{error} {detail}").trim().to_string()),
        _ => SourceError::Other(if detail.is_empty() { error } else { detail }),
    })
}

impl Bridge {
    /// Using the iCloud domain from config (`com`, or `cn` for Mainland China iCloud).
    pub fn start(apple_id: &str, session_dir: &Path, log: &Path) -> anyhow::Result<Bridge> {
        let mut cmd = bridge_command()?;
        let domain = crate::config::Config::load().map(|c| c.domain).unwrap_or_default();
        // Only pass if non-default: an older bridge may not know the option.
        if domain != crate::config::Domain::Com {
            cmd.arg("--domain").arg(domain.as_str());
        }
        Self::start_with(cmd, apple_id, session_dir, log)
    }

    pub fn start_with(mut cmd: Command, apple_id: &str, session_dir: &Path, log: &Path) -> anyhow::Result<Bridge> {
        std::fs::create_dir_all(session_dir)?;
        if let Some(p) = log.parent() {
            std::fs::create_dir_all(p)?;
        }
        crate::logger::rotate(log);
        let stderr = std::fs::OpenOptions::new().create(true).append(true).open(log)?;
        cmd.arg("--cookies")
            .arg(session_dir)
            .arg("--apple-id")
            .arg(apple_id)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(stderr));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn().map_err(|e| anyhow::anyhow!("failed to spawn bridge: {e}"))?;
        let stdin = child.stdin.take().expect("bridge stdin");
        let stdout = BufReader::new(child.stdout.take().expect("bridge stdout"));
        Ok(Bridge { child, stdin, stdout })
    }

    fn send(&mut self, v: &Value) -> Result<(), SourceError> {
        let mut line = v.to_string();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| SourceError::Other(format!("cannot write to bridge: {e}")))
    }

    fn read(&mut self) -> Result<Value, SourceError> {
        let mut line = String::new();
        let n = self
            .stdout
            .read_line(&mut line)
            .map_err(|e| SourceError::Other(format!("cannot read from bridge: {e}")))?;
        if n == 0 {
            return Err(SourceError::Other("bridge exited unexpectedly (see puente.log)".into()));
        }
        serde_json::from_str(&line).map_err(|e| SourceError::Other(format!("invalid bridge response: {e}: {line}")))
    }

    pub fn session(&mut self) -> Result<(), SourceError> {
        self.send(&json!({"cmd": "session"}))?;
        check(&self.read()?)
    }

    /// Returns `true` if a 2FA code is also required.
    pub fn login(&mut self, password: &str) -> Result<bool, SourceError> {
        self.send(&json!({"cmd": "login", "password": password}))?;
        let v = self.read()?;
        check(&v)?;
        Ok(v["requires_2fa"].as_bool().unwrap_or(false))
    }

    pub fn code_2fa(&mut self, code: &str) -> Result<(), SourceError> {
        self.send(&json!({"cmd": "code_2fa", "code": code}))?;
        check(&self.read()?)
    }
}

impl IcloudSource for Bridge {
    fn list(&mut self, on_asset: &mut dyn FnMut(IcloudAsset) -> bool) -> Result<usize, SourceError> {
        self.send(&json!({"cmd": "list"}))?;
        loop {
            let v = self.read()?;
            if let Some(a) = v.get("asset") {
                let asset: IcloudAsset = serde_json::from_value(a.clone())
                    .map_err(|e| SourceError::Other(format!("invalid asset from bridge: {e}")))?;
                if !on_asset(asset) {
                    let _ = self.child.kill();
                    return Err(SourceError::Cancelled);
                }
                continue;
            }
            if v.get("warning").is_some() {
                continue;
            }
            check(&v)?;
            return Ok(v["total"].as_u64().unwrap_or(0) as usize);
        }
    }

    fn refresh(&mut self, ids: &[String], on_asset: &mut dyn FnMut(IcloudAsset) -> bool) -> Result<Vec<String>, SourceError> {
        self.send(&json!({"cmd": "refresh", "ids": ids}))?;
        loop {
            let v = self.read()?;
            if let Some(a) = v.get("asset") {
                let asset: IcloudAsset = serde_json::from_value(a.clone())
                    .map_err(|e| SourceError::Other(format!("invalid asset from bridge: {e}")))?;
                if !on_asset(asset) {
                    let _ = self.child.kill();
                    return Err(SourceError::Cancelled);
                }
                continue;
            }
            if v.get("warning").is_some() {
                continue;
            }
            check(&v)?;
            return Ok(v["missing"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default());
        }
    }

    fn delete(&mut self, ids: &[String]) -> Result<DeleteResult, SourceError> {
        self.send(&json!({"cmd": "delete", "ids": ids}))?;
        let v = self.read()?;
        check(&v)?;
        Ok(parse_result(&v, "deleted"))
    }

    fn albums(&mut self, on_album: &mut dyn FnMut(IcloudAlbum)) -> Result<(), SourceError> {
        self.send(&json!({"cmd": "albums"}))?;
        loop {
            let v = self.read()?;
            if let Some(a) = v.get("album") {
                on_album(serde_json::from_value(a.clone()).map_err(|e| SourceError::Other(format!("invalid album from bridge: {e}")))?);
                continue;
            }
            if v.get("warning").is_some() {
                continue;
            }
            return check(&v);
        }
    }

    fn restore(&mut self, ids: &[String]) -> Result<DeleteResult, SourceError> {
        self.send(&json!({"cmd": "restore", "ids": ids}))?;
        let v = self.read()?;
        check(&v)?;
        Ok(parse_result(&v, "restored"))
    }
}

/// `{"<done_key>": [...], "failed": [{"id", "error"}]}` from the bridge.
fn parse_result(v: &Value, done_key: &str) -> DeleteResult {
    let deleted = v[done_key]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let failed = v["failed"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| (x["id"].as_str().unwrap_or("").to_string(), x["error"].as_str().unwrap_or("").to_string()))
                .collect()
        })
        .unwrap_or_default();
    DeleteResult { deleted, failed }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
