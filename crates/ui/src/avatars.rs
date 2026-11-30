//! GitHub profile pictures for PR authors and commenters, downloaded once
//! into `<app support>/avatars/<login>.png` and drawn from disk. Until a
//! picture is there (or offline), the letter avatar stands in.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime};

/// Pictures older than this are fetched again (people change them).
const MAX_AGE: Duration = Duration::from_secs(7 * 86_400);

/// What the view knows about each login's picture.
#[derive(Default)]
pub struct Avatars {
    /// `Some(path)` = on disk; `None` = asked for (or failed), don't ask again.
    known: RefCell<HashMap<String, Option<PathBuf>>>,
    /// Logins seen in this frame without a picture yet.
    wanted: RefCell<HashSet<String>>,
}

impl Avatars {
    /// The picture of `login`, if downloaded. A login seen for the first
    /// time is queued for [`take_wanted`](Self::take_wanted).
    pub fn path(&self, login: &str) -> Option<PathBuf> {
        if let Some(known) = self.known.borrow().get(login) {
            return known.clone();
        }
        let file = dir().map(|d| file_for(&d, login));
        let fresh = file.as_deref().is_some_and(is_fresh);
        let on_disk = file.filter(|f| f.exists());
        if !fresh && valid_login(login) {
            self.wanted.borrow_mut().insert(login.to_string());
        }
        // A stale picture is still shown while the new one downloads.
        self.known
            .borrow_mut()
            .insert(login.to_string(), on_disk.clone());
        on_disk
    }

    /// Logins to download now (each only once per run).
    pub fn take_wanted(&self) -> Vec<String> {
        self.wanted.borrow_mut().drain().collect()
    }

    /// A download finished.
    pub fn loaded(&self, login: &str, path: Option<PathBuf>) {
        if path.is_some() {
            self.known.borrow_mut().insert(login.to_string(), path);
        }
    }
}

/// GitHub logins: letters, digits and single hyphens, at most 39 chars.
/// Anything else (bots like `app[bot]`) is not fetched, so a name can never
/// escape the cache dir.
pub fn valid_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 39
        && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !login.starts_with('-')
}

pub fn dir() -> Option<PathBuf> {
    crate::session::app_support_dir().map(|d| d.join("avatars"))
}

fn file_for(dir: &Path, login: &str) -> PathBuf {
    dir.join(format!("{}.png", login.to_ascii_lowercase()))
}

fn is_fresh(file: &Path) -> bool {
    std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < MAX_AGE)
}

/// Download `login`'s picture (blocking; run it in the background).
pub fn fetch(login: &str) -> Option<PathBuf> {
    if !valid_login(login) {
        return None;
    }
    let dir = dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let file = file_for(&dir, login);
    let tmp = file.with_extension("part");
    let ok = shell::platform::command("curl")
        .args(["-sfL", "--max-time", "15", "-o"])
        .arg(&tmp)
        .arg(format!("https://github.com/{login}.png?size=96"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    std::fs::rename(&tmp, &file).ok()?;
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_logins_are_fetched() {
        assert!(valid_login("0xmmhh"));
        assert!(valid_login("dmtr-Kovalenko"));
        assert!(!valid_login(""));
        assert!(!valid_login("../etc"));
        assert!(!valid_login("app[bot]"));
        assert!(!valid_login("-x"));
        assert!(!valid_login(&"a".repeat(40)));
    }

    #[test]
    fn a_login_is_wanted_once() {
        let a = Avatars::default();
        // No file for this login anywhere: asked for once, then remembered.
        assert_eq!(a.path("nobody-has-this-login-x9"), None);
        assert_eq!(
            a.take_wanted(),
            vec!["nobody-has-this-login-x9".to_string()]
        );
        assert_eq!(a.path("nobody-has-this-login-x9"), None);
        assert!(a.take_wanted().is_empty());
        a.loaded(
            "nobody-has-this-login-x9",
            Some(PathBuf::from("/tmp/x.png")),
        );
        assert_eq!(
            a.path("nobody-has-this-login-x9"),
            Some(PathBuf::from("/tmp/x.png"))
        );
    }
}
