//! Ensures only one process operates on a destination at a time.
use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

pub struct Lock {
    _file: File,
}

fn open(data_dir: &Path) -> std::io::Result<File> {
    std::fs::create_dir_all(data_dir)?;
    OpenOptions::new().create(true).read(true).write(true).truncate(false).open(data_dir.join("engine.lock"))
}

/// `Ok(None)` if another process already holds it.
pub fn try_acquire(data_dir: &Path) -> std::io::Result<Option<Lock>> {
    let f = open(data_dir)?;
    match f.try_lock() {
        Ok(()) => Ok(Some(Lock { _file: f })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Waits until acquired.
pub fn wait_acquire(data_dir: &Path) -> std::io::Result<Lock> {
    let f = open(data_dir)?;
    f.lock()?;
    Ok(Lock { _file: f })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_while_alive() {
        let d = tempfile::tempdir().unwrap();
        let a = try_acquire(d.path()).unwrap();
        assert!(a.is_some());
        assert!(try_acquire(d.path()).unwrap().is_none());
        drop(a);
        assert!(try_acquire(d.path()).unwrap().is_some());
    }
}
