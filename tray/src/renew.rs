//! The icon starts again by itself once its program is replaced by another version: an update
//! leaves the old one running, and who updated would have what is new only from the next login.
//!
//! It waits for a moment when nothing is lost: the power is there, and no shutdown is under way.

use std::convert::Infallible;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::i18n::{t, tf};
use crate::notify;
use crate::nut::UpsData;

// ---------------------------
//   File
// ---------------------------
/// What tells the file of a program from the one that takes its place: the disk, the number on it,
/// the size and the time it was written.
type File = (u64, u64, u64, i64, i64);

/// The file at a path; None while there is none, as halfway through an update.
fn file_at(path: &Path) -> Option<File> {
    let file = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
    Some((file.dev(), file.ino(), file.size(), file.mtime(), file.mtime_nsec()))
}

// ---------------------------
//   Renewal
// ---------------------------
/// Watches the program of the icon from one reading to the next.
pub struct Renewal {
    /// Where the program is; None when the system does not say.
    path: Option<PathBuf>,
    /// The file that runs, or one that was found not to start: neither is worth a new start.
    known: Option<File>,
    /// Another file seen there at the last reading: one still there at the next is whole.
    seen: Option<File>,
    /// Whether the last reading that came had the power on.
    calm: bool,
}

// ---------------------------
//   Renewal impl
// ---------------------------
impl Renewal {
    /// Starts with the program that runs now.
    pub fn new() -> Self {
        let path = std::env::current_exe().ok();
        Self {
            known: path.as_deref().and_then(file_at),
            path,
            seen: None,
            calm: true,
        }
    }

    /// Takes a reading, and whether something is under way that a new start would cut short. With a
    /// new version there, and nothing in the way, the program becomes that one and this does not
    /// return.
    pub fn observe(&mut self, result: &Result<UpsData, String>, busy: bool) {
        if let Ok(data) = result {
            self.calm = !data.has_flag("OB");
        }
        let Some(path) = self.path.clone() else { return };
        if !self.due(file_at(&path), busy) {
            return;
        }
        let Err(e) = start_again(&path);
        eprintln!("ups-gui: {}", tf("app.not_renewed", &[&e]));
    }

    /// Whether the program is to start again, with that file there now. A file is tried once.
    fn due(&mut self, now: Option<File>, busy: bool) -> bool {
        let new = now.filter(|_| now != self.known);
        let whole = new.is_some() && new == self.seen;
        self.seen = new;
        if !whole || busy || !self.calm {
            return false;
        }
        self.known = new;
        true
    }
}

// ---------------------------
//   start_again
// ---------------------------
/// Becomes the program at that path, with the window left closed; it returns only when it cannot,
/// with why. The number of the process stays, so for the desktop and for systemd it is the same one.
fn start_again(path: &Path) -> Result<Infallible, String> {
    // One that does not start, for a library that is not there yet, would leave no icon at all.
    let works = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !works.success() {
        return Err(works.to_string());
    }
    eprintln!("ups-gui: {}", t("app.renewed"));
    notify::finish();
    Err(Command::new(path).arg("--hidden").exec().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: Option<File> = Some((1, 10, 100, 0, 0));
    const NEW: Option<File> = Some((1, 11, 100, 0, 0));
    const NEWER: Option<File> = Some((1, 12, 100, 0, 0));

    fn renewal() -> Renewal {
        Renewal {
            path: None,
            known: OLD,
            seen: None,
            calm: true,
        }
    }

    fn reading(status: &str) -> UpsData {
        let mut data = UpsData::default();
        data.vars.insert("ups.status".into(), status.into());
        data
    }

    #[test]
    fn a_new_version_is_started_once_it_is_whole() {
        let mut renewal = renewal();
        assert!(!renewal.due(OLD, false));
        // Taken away, then put there, then changed again before it settles.
        for now in [None, NEW, NEWER] {
            assert!(!renewal.due(now, false));
        }
        assert!(renewal.due(NEWER, false));
        // One that did not start is not tried again; the next one is.
        assert!(!renewal.due(NEWER, false));
        assert!(!renewal.due(NEW, false));
        assert!(renewal.due(NEW, false));
    }

    #[test]
    fn it_waits_for_the_power_and_for_a_shutdown_under_way() {
        let mut renewal = renewal();
        assert!(!renewal.due(NEW, false));
        renewal.observe(&Ok(reading("OB DISCHRG")), false);
        assert!(!renewal.due(NEW, false));
        // A server gone silent in a blackout does not mean the power is back.
        renewal.observe(&Err("no answer".into()), false);
        assert!(!renewal.due(NEW, false));
        renewal.observe(&Ok(reading("OL CHRG")), false);
        assert!(!renewal.due(NEW, true));
        assert!(renewal.due(NEW, false));
    }

    #[test]
    fn a_file_is_told_from_the_one_that_takes_its_place() {
        let base = std::env::temp_dir().join(format!("ups-gui-renew-test-{}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let (program, other) = (base.join("program"), base.join("other"));
        assert_eq!(file_at(&program), None);
        fs::write(&program, "one").unwrap();
        let before = file_at(&program);
        assert!(before.is_some());
        assert_eq!(file_at(&program), before);
        fs::write(&other, "two").unwrap();
        fs::rename(&other, &program).unwrap();
        assert_ne!(file_at(&program), before);
        assert_eq!(file_at(&base), None);
        fs::remove_dir_all(&base).unwrap();
    }
}
