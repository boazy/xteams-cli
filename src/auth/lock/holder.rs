//! Who holds `refresh.lock`: whether its recorded PID is still running, and how to
//! reap a lock whose holder died without running its `Drop` (e.g. killed by a
//! scheduler timeout). Local-machine only: the PID is meaningless on another host.

use std::io;
use std::path::Path;

/// Whether the process that wrote a lock is still running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Liveness {
    Alive,
    Dead,
    /// Cannot tell (unsupported platform, PID out of range, unexpected error). Callers
    /// treat it like `Alive` and fall back to the age-based stale handling.
    Unknown,
}

/// `kill(pid, 0)` semantics: success or `EPERM` (exists, owned by someone else) means
/// alive, `ESRCH` means dead. A zombie still counts as alive until it is reaped.
#[cfg(unix)]
pub(super) fn liveness(pid: u32) -> Liveness {
    // PID 0 and negative values address process groups, never a single process.
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return Liveness::Unknown;
    };
    if pid <= 0 {
        return Liveness::Unknown;
    }
    // SAFETY: signal 0 performs only the existence/permission check; nothing is sent.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return Liveness::Alive;
    }
    match io::Error::last_os_error().raw_os_error() {
        Some(libc::ESRCH) => Liveness::Dead,
        Some(libc::EPERM) => Liveness::Alive,
        _ => Liveness::Unknown,
    }
}

#[cfg(not(unix))]
pub(super) fn liveness(_pid: u32) -> Liveness {
    Liveness::Unknown
}

/// Remove the lock at `path` iff it still holds `seen` (the dead holder's content).
/// The lock is first renamed to a private name — atomic, so at most one contender
/// takes it — and only deleted if what we took is `seen`. If a new holder replaced
/// the lock in the meantime, its lock is linked back (never clobbering a newer one).
pub(super) fn reap(path: &Path, seen: &str) -> io::Result<()> {
    let mut grave = path.as_os_str().to_owned();
    grave.push(format!(".reap-{}", uuid::Uuid::new_v4()));
    let grave = Path::new(&grave);
    match std::fs::rename(path, grave) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()), // already gone
        Err(e) => return Err(e),
    }
    if std::fs::read_to_string(grave).ok().as_deref() != Some(seen) {
        let _ = std::fs::hard_link(grave, path);
    }
    std::fs::remove_file(grave)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn current_process_is_alive() {
        assert_eq!(liveness(std::process::id()), Liveness::Alive);
    }

    #[cfg(unix)]
    #[test]
    fn reaped_child_is_dead() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert_eq!(liveness(pid), Liveness::Dead);
    }

    #[cfg(unix)]
    #[test]
    fn group_addressing_pids_are_unknown() {
        assert_eq!(liveness(0), Liveness::Unknown);
        assert_eq!(liveness(u32::MAX), Liveness::Unknown);
    }

    fn temp_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("xteams-reap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reap_removes_matching_lock() {
        let dir = temp_dir();
        let path = dir.join("refresh.lock");
        std::fs::write(&path, "dead").unwrap();
        reap(&path, "dead").unwrap();
        assert!(!path.exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "no leftovers");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reap_restores_a_lock_that_changed_hands() {
        let dir = temp_dir();
        let path = dir.join("refresh.lock");
        std::fs::write(&path, "new holder").unwrap();
        reap(&path, "dead").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new holder");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no leftovers");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reap_of_vanished_lock_is_ok() {
        let dir = temp_dir();
        reap(&dir.join("refresh.lock"), "dead").unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
