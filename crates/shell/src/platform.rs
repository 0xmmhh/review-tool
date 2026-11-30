//! What differs between macOS, Windows and Linux (T-175): where the app keeps
//! its files, the home folder, how a command line runs, finding a program on
//! `PATH`, and starting child processes without a console window on Windows.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The user's home folder: `$HOME`, else `%USERPROFILE%` (Windows sets no `HOME`).
pub fn home_dir() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The app's own folder, without the `$REVIEW_HOME` override:
/// `~/Library/Application Support/review` on macOS, `%APPDATA%\review` on
/// Windows, `$XDG_DATA_HOME/review` (or `~/.local/share/review`) elsewhere.
pub fn data_dir() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(home_dir()?.join("Library/Application Support/review"))
    } else if cfg!(windows) {
        let appdata = std::env::var_os("APPDATA").filter(|v| !v.is_empty());
        match appdata {
            Some(d) => Some(PathBuf::from(d).join("review")),
            None => Some(home_dir()?.join("AppData").join("Roaming").join("review")),
        }
    } else {
        let xdg = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty());
        match xdg {
            Some(d) => Some(PathBuf::from(d).join("review")),
            None => Some(home_dir()?.join(".local/share/review")),
        }
    }
}

/// How to install the GitHub CLI here.
pub const INSTALL_GH: &str = if cfg!(windows) {
    "winget install --id GitHub.cli"
} else if cfg!(target_os = "macos") {
    "brew install gh"
} else {
    "see cli.github.com for your package manager"
};

/// Windows: `CREATE_NO_WINDOW`, so a GUI app's `git`/`gh` calls do not flash
/// a console window each.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `Command::new(program)` that opens no console window on Windows.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    hide_window(&mut cmd);
    cmd
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// A command line run by the system shell: `/bin/sh -c LINE`, or on Windows
/// `cmd /C LINE` (so npm's `.cmd` shims such as `claude-code-acp` start too).
pub fn shell_command(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = command("cmd");
        // Passed as is: Rust's quoting would wrap the line in quotes cmd misreads.
        cmd.arg("/C").raw_arg(line);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = command("/bin/sh");
        cmd.arg("-c").arg(line);
        cmd
    }
}

/// The file names `prog` may have on disk: itself, and on Windows also with
/// each `%PATHEXT%` extension (`gh.exe`, `npx.cmd`).
fn candidates(prog: &str) -> Vec<OsString> {
    let mut names = vec![OsString::from(prog)];
    if cfg!(windows) && Path::new(prog).extension().is_none() {
        let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        for ext in exts.split(';').filter(|e| !e.is_empty()) {
            names.push(OsString::from(format!(
                "{prog}{}",
                ext.to_ascii_lowercase()
            )));
        }
    }
    names
}

/// Where `prog` is, searching `path` (a `PATH`-style list). A name with a
/// path separator is checked as it is.
pub fn find_program(prog: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    if prog.contains('/') || prog.contains('\\') {
        return candidates(prog)
            .into_iter()
            .map(PathBuf::from)
            .find(|p| p.is_file());
    }
    std::env::split_paths(path).find_map(|dir| {
        candidates(prog)
            .into_iter()
            .map(|n| dir.join(n))
            .find(|p| p.is_file())
    })
}

/// A path as people write it: Windows' `canonicalize` returns `\\?\C:\…`,
/// which `git -C` accepts but reads badly on screen. Other paths are unchanged.
pub fn simplify(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        Some(rest) if rest.starts_with(r"UNC\") => PathBuf::from(format!(r"\\{}", &rest[4..])),
        _ => path,
    }
}

/// Key text as this platform writes it: on Windows and Linux `⌘` reads
/// `Ctrl+`, `⌥` `Alt+` and `⇧` `Shift+` (`⇧⌘↵` → `Shift+Ctrl+↵`). The Ctrl of
/// a vim key stays `^` (`^D`). Unchanged on macOS.
pub fn key_text(s: &str) -> String {
    if cfg!(target_os = "macos") {
        return s.to_string();
    }
    pc_key_text(s)
}

fn pc_key_text(s: &str) -> String {
    s.replace('⌘', "Ctrl+")
        .replace('⌥', "Alt+")
        .replace('⇧', "Shift+")
}

/// `path` with the home folder shown as `~`.
pub fn home_relative(path: &Path) -> String {
    let shown = path.display().to_string();
    match home_dir().map(|h| h.display().to_string()) {
        Some(home) if !home.is_empty() && shown.starts_with(&home) => {
            format!("~{}", &shown[home.len()..])
        }
        _ => shown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_windows_paths_read_plainly() {
        assert_eq!(
            simplify(PathBuf::from(r"\\?\C:\Users\a\repo")),
            PathBuf::from(r"C:\Users\a\repo")
        );
        assert_eq!(
            simplify(PathBuf::from(r"\\?\UNC\srv\share\r")),
            PathBuf::from(r"\\srv\share\r")
        );
        assert_eq!(simplify(PathBuf::from("/tmp/x")), PathBuf::from("/tmp/x"));
    }

    #[test]
    fn programs_are_found_on_the_given_path() {
        let t = std::env::temp_dir().join(format!("review-find-{}", std::process::id()));
        std::fs::create_dir_all(&t).unwrap();
        let file = if cfg!(windows) { "tool.exe" } else { "tool" };
        std::fs::write(t.join(file), "").unwrap();
        let path = std::env::join_paths([&t]).unwrap();
        assert_eq!(find_program("tool", &path), Some(t.join(file)));
        assert_eq!(find_program("missing", &path), None);
        std::fs::remove_dir_all(&t).ok();
    }

    #[test]
    fn pc_key_text_spells_modifiers_out() {
        assert_eq!(pc_key_text("⌘B"), "Ctrl+B");
        assert_eq!(pc_key_text("⇧⌘↵"), "Shift+Ctrl+↵");
        assert_eq!(pc_key_text("^D"), "^D");
    }

    #[test]
    fn the_shell_runs_a_command_line() {
        let out = shell_command("echo hi").output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("hi"));
    }
}
