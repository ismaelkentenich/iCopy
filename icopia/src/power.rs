//! Prevents the computer from sleeping while the guard is alive.
//! Windows: `SetThreadExecutionState` (per thread). macOS: `caffeinate -i -w <pid>` as a child
//! process (`-w` exits automatically if iCopy dies, so the Mac is never stuck awake).

#[cfg(windows)]
pub struct KeepAwake {
    _no_send: std::marker::PhantomData<*const ()>,
}

#[cfg(windows)]
impl KeepAwake {
    pub fn activate() -> KeepAwake {
        use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        KeepAwake { _no_send: std::marker::PhantomData }
    }
}

#[cfg(windows)]
impl Drop for KeepAwake {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS};
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

#[cfg(not(windows))]
pub struct KeepAwake {
    child: Option<std::process::Child>,
}

#[cfg(not(windows))]
impl KeepAwake {
    pub fn activate() -> KeepAwake {
        let child = std::process::Command::new("caffeinate")
            .args(["-i", "-w", &std::process::id().to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok();
        KeepAwake { child }
    }

    #[cfg(test)]
    fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(|h| h.id())
    }
}

#[cfg(not(windows))]
impl Drop for KeepAwake {
    fn drop(&mut self) {
        if let Some(mut h) = self.child.take() {
            let _ = h.kill();
            let _ = h.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn activate_and_drop() {
        let g = super::KeepAwake::activate();
        drop(g);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn caffeinate_lives_while_guard_lives() {
        let alive = |pid: u32| std::process::Command::new("kill").args(["-0", &pid.to_string()]).status().map(|s| s.success()).unwrap_or(false);
        let g = super::KeepAwake::activate();
        let pid = g.pid().expect("caffeinate launched");
        assert!(alive(pid));
        drop(g);
        assert!(!alive(pid), "when guard is dropped, caffeinate exits");
    }
}
