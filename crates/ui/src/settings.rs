//! User settings (T-040): `~/Library/Application Support/review/settings.json`.
//!
//! Each value resolves as: environment variable (dev and one-off runs) >
//! the file > the built-in default. The file is written with the defaults
//! on first run so there is something to edit; unknown keys are ignored and
//! missing ones take their default.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The ACP agent to start (`REVIEW_AGENT_CMD`).
    pub agent_cmd: Option<String>,
    /// Opacity of the dark tint over the blurred desktop, 0–255
    /// (`REVIEW_GLASS_TINT`, hex).
    pub glass_tint: Option<u8>,
    /// "glass" (default) or "aurora" (`REVIEW_BACKDROP`).
    pub backdrop: Option<String>,
    /// Replace motion with short fades (`REVIEW_REDUCED_MOTION`); unset
    /// follows macOS "Reduce motion".
    pub reduced_motion: Option<bool>,
    /// Where PR repositories are cloned (`REVIEW_WORKSPACE`).
    pub workspace: Option<PathBuf>,
}

impl Settings {
    /// What a fresh settings file holds: the current defaults.
    pub fn defaults() -> Self {
        Self {
            agent_cmd: Some(agent::acp::DEFAULT_AGENT_CMD.to_string()),
            glass_tint: Some(crate::chrome::GLASS_TINT),
            backdrop: Some("glass".into()),
            reduced_motion: None,
            workspace: None,
        }
    }

    /// Read `path`; a missing or broken file gives the defaults (a broken
    /// one is reported on stderr, never fatal).
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                eprintln!("review: ignoring {}: {e}", path.display());
                Self::defaults()
            }),
            Err(_) => Self::defaults(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, json + "\n")
    }
}

/// The settings file's path (`$REVIEW_HOME` is honoured via
/// `app_support_dir`).
pub fn path() -> Option<PathBuf> {
    crate::session::app_support_dir().map(|d| d.join("settings.json"))
}

/// The settings, read once. Creates the file with the defaults if missing.
pub fn get() -> &'static Settings {
    static SETTINGS: OnceLock<Settings> = OnceLock::new();
    SETTINGS.get_or_init(|| {
        // Tests never read or write the user's real file.
        if cfg!(test) {
            return Settings::default();
        }
        let Some(p) = path() else {
            return Settings::defaults();
        };
        if !p.exists() {
            let _ = Settings::defaults().save(&p);
        }
        Settings::load(&p)
    })
}

/// Environment first, then the file, then the default.
fn resolve<T>(env: Option<T>, file: Option<T>, default: T) -> T {
    env.or(file).unwrap_or(default)
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

pub fn agent_cmd() -> String {
    resolve(
        env("REVIEW_AGENT_CMD"),
        get().agent_cmd.clone(),
        agent::acp::DEFAULT_AGENT_CMD.to_string(),
    )
}

pub fn glass_tint() -> u8 {
    let from_env = env("REVIEW_GLASS_TINT")
        .and_then(|v| u8::from_str_radix(v.trim_start_matches("0x"), 16).ok());
    resolve(from_env, get().glass_tint, crate::chrome::GLASS_TINT)
}

pub fn aurora() -> bool {
    resolve(
        env("REVIEW_BACKDROP"),
        get().backdrop.clone(),
        "glass".into(),
    ) == "aurora"
}

/// `None` = follow the system.
pub fn reduced_motion() -> Option<bool> {
    env("REVIEW_REDUCED_MOTION")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .or(get().reduced_motion)
}

pub fn workspace() -> Option<PathBuf> {
    env("REVIEW_WORKSPACE")
        .map(PathBuf::from)
        .or_else(|| get().workspace.clone())
        .or_else(|| crate::session::app_support_dir().map(|d| d.join("workspace")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_files_keep_the_other_defaults_and_unknown_keys_are_ignored() {
        let s: Settings =
            serde_json::from_str(r#"{"agent_cmd":"opencode acp","colour":"red"}"#).unwrap();
        assert_eq!(s.agent_cmd.as_deref(), Some("opencode acp"));
        assert_eq!(s.glass_tint, None);
    }

    #[test]
    fn the_environment_beats_the_file_which_beats_the_default() {
        assert_eq!(resolve(Some(1), Some(2), 3), 1);
        assert_eq!(resolve(None, Some(2), 3), 2);
        assert_eq!(resolve(None::<u8>, None, 3), 3);
    }

    #[test]
    fn a_saved_file_loads_back_and_a_broken_one_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        let mut s = Settings::defaults();
        s.glass_tint = Some(0x40);
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(Settings::load(&p), Settings::defaults());
        assert_eq!(
            Settings::load(&dir.path().join("missing.json")),
            Settings::defaults()
        );
    }
}
