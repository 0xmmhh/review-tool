//! First-run setup (T-111): what a new user needs before the queue works —
//! the GitHub CLI, signed in, and an ACP agent — checked in the background,
//! shown as a short checklist with the fix for each missing piece. Signing
//! in runs `gh auth login --web`: the app shows the one-time code and opens
//! GitHub's device page.

use crate::components::{self, ButtonKind};
use gpui::{FontWeight, div, prelude::*, px, rgb, rgba};
use shell::Theme;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;

/// What the checks found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    /// `gh` runs.
    pub gh: bool,
    /// The GitHub login `gh` is signed in as.
    pub user: Option<String>,
    /// The configured agent's program is installed.
    pub agent_ok: bool,
    /// Installed agents to switch to: (name, command).
    pub agents: Vec<(&'static str, &'static str)>,
}

impl Check {
    pub fn all_good(&self) -> bool {
        self.gh && self.user.is_some() && self.agent_ok
    }
}

fn path() -> String {
    agent::acp::login_path().unwrap_or_else(|| std::env::var("PATH").unwrap_or_default())
}

/// Whether the configured agent's program is installed (T-167).
pub fn agent_installed() -> bool {
    program_found(&crate::settings::agent_cmd())
}

fn program_found(cmd: &str) -> bool {
    let Some(prog) = cmd.split_whitespace().next() else {
        return false;
    };
    if prog.contains('/') {
        return std::path::Path::new(prog).is_file();
    }
    std::env::split_paths(&path()).any(|d| d.join(prog).is_file())
}

/// Run the checks (blocking: a few `gh` calls; run it in the background).
pub fn run_checks() -> Check {
    let gh = program_found("gh");
    let user = gh
        .then(|| {
            Command::new("gh")
                .args(["api", "user", "--jq", ".login"])
                .env("PATH", path())
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|u| !u.is_empty())
        })
        .flatten();
    Check {
        gh,
        user,
        agent_ok: program_found(&crate::settings::agent_cmd()),
        agents: crate::settings::installed_agents(),
    }
}

/// The one-time code in a line of `gh auth login --web` output
/// ("! First copy your one-time code: ABCD-1234").
pub fn device_code(line: &str) -> Option<String> {
    let rest = &line[line.find("one-time code:")? + "one-time code:".len()..];
    let code = rest.split_whitespace().next()?;
    let ok = code.len() == 9
        && code.char_indices().all(|(i, c)| {
            if i == 4 {
                c == '-'
            } else {
                c.is_ascii_alphanumeric()
            }
        });
    ok.then(|| code.to_string())
}

/// GitHub's device sign-in page.
pub const DEVICE_URL: &str = "https://github.com/login/device";

/// What the sign-in reports while it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginMsg {
    Code(String),
    Done(Result<(), String>),
}

/// Start `gh auth login --web` and report the code, then the outcome.
pub fn start_login() -> mpsc::Receiver<LoginMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let child = Command::new("gh")
            .args([
                "auth",
                "login",
                "--hostname",
                "github.com",
                "--git-protocol",
                "https",
                "--web",
                "--clipboard",
                "--skip-ssh-key",
            ])
            .env("PATH", path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(LoginMsg::Done(Err(e.to_string())));
                return;
            }
        };
        let mut last = String::new();
        if let Some(err) = child.stderr.take() {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if let Some(code) = device_code(&line) {
                    let _ = tx.send(LoginMsg::Code(code));
                }
                if !line.trim().is_empty() {
                    last = line.trim().to_string();
                }
            }
        }
        let ok = child.wait().is_ok_and(|s| s.success());
        let _ = tx.send(LoginMsg::Done(if ok { Ok(()) } else { Err(last) }));
    });
    rx
}

/// Where the sign-in stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Login {
    #[default]
    Idle,
    Starting,
    Code(String),
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub struct State {
    /// `None` while checking.
    pub check: Option<Check>,
    pub login: Login,
}

/// What a click in the setup panel asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    SignIn,
    OpenDevicePage,
    Copy(String),
    UseAgent(&'static str),
    Recheck,
    Close,
}

pub type Handler = Rc<dyn Fn(Event, &mut gpui::App)>;

/// Commands that install an ACP agent, offered when none is installed.
const INSTALL: &[(&str, &str)] = &[
    (
        "Claude Code",
        "npm install -g @zed-industries/claude-code-acp",
    ),
    ("Gemini", "npm install -g @google/gemini-cli"),
    ("Codex", "npm install -g @zed-industries/codex-acp"),
];

/// What a key does in the checklist (T-113): `↵` the next thing to do,
/// `1`–`9` picks an agent (or copies its install command), `r` checks
/// again, `esc` / `q` closes.
pub fn key(st: &State, key: &str) -> Option<Event> {
    let check = st.check.as_ref();
    match key {
        "escape" | "q" => Some(Event::Close),
        "r" => Some(Event::Recheck),
        "enter" => Some(match (check, &st.login) {
            (Some(c), _) if !c.gh => Event::Copy(INSTALL_GH.into()),
            (Some(c), Login::Idle | Login::Failed(_)) if c.user.is_none() => Event::SignIn,
            (Some(c), Login::Code(_)) if c.user.is_none() => Event::OpenDevicePage,
            _ => Event::Close,
        }),
        digit => {
            let n = digit.parse::<usize>().ok()?.checked_sub(1)?;
            let c = check.filter(|c| !c.agent_ok)?;
            if c.agents.is_empty() {
                INSTALL.get(n).map(|&(_, cmd)| Event::Copy(cmd.into()))
            } else {
                c.agents.get(n).map(|&(_, cmd)| Event::UseAgent(cmd))
            }
        }
    }
}

const INSTALL_GH: &str = "brew install gh";

fn button(
    t: &Theme,
    id: &'static str,
    kind: ButtonKind,
    label: &str,
    key: &str,
    ev: Event,
    on: &Handler,
) -> gpui::Stateful<gpui::Div> {
    let on = on.clone();
    components::button(t, id, kind, None, label, Some(key))
        .on_click(move |_, _, cx| on(ev.clone(), cx))
}

fn command(t: &Theme, id: (&'static str, usize), cmd: &str, key: &str, on: &Handler) -> gpui::Div {
    let on = on.clone();
    let text = cmd.to_string();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .px(px(8.))
                .py(px(3.))
                .rounded(px(crate::settings::rr(6.)))
                .bg(rgba(t.colors.glass_hover))
                .font_family(crate::diffview::mono())
                .text_size(crate::components::fs(13.))
                .child(cmd.to_string()),
        )
        .child(
            div()
                .id(id)
                .cursor_pointer()
                .text_size(crate::components::fs(13.))
                .text_color(rgb(t.colors.brand))
                .on_click(move |_, _, cx| on(Event::Copy(text.clone()), cx))
                .child("Copy"),
        )
        .child(components::keycap(t, key.to_string()))
}

fn item(t: &Theme, ok: Option<bool>, title: &str, body: gpui::Div) -> gpui::Div {
    let (mark, color) = match ok {
        Some(true) => ("✓", t.colors.success),
        Some(false) => ("✕", t.colors.deletion),
        None => ("…", t.colors.muted),
    };
    div()
        .flex()
        .gap(px(14.))
        .px(px(14.))
        .py(px(12.))
        .rounded(px(crate::settings::rr(10.)))
        .bg(rgba(t.colors.glass_subtle))
        .child(
            div()
                .w(px(20.))
                .flex_none()
                .text_size(crate::components::fs(17.))
                .text_color(rgb(color))
                .child(mark),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(crate::components::fs(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_string()),
                )
                .child(
                    body.text_size(crate::components::fs(14.))
                        .text_color(rgb(t.colors.muted)),
                ),
        )
}

/// The checklist over a dimmed screen.
pub fn render(t: &Theme, st: &State, on: &Handler) -> gpui::Div {
    let github = match &st.check {
        None => item(t, None, "GitHub", div().child("Checking…")),
        Some(c) if !c.gh => item(
            t,
            Some(false),
            "GitHub CLI",
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    "Review talks to GitHub through the GitHub CLI. Install it, then check again:",
                )
                .child(command(t, ("copy-gh", 0), INSTALL_GH, "↵", on)),
        ),
        Some(Check { user: Some(u), .. }) => item(
            t,
            Some(true),
            "GitHub",
            div().child(format!("Signed in as {u}")),
        ),
        Some(_) => item(
            t,
            Some(false),
            "GitHub",
            match &st.login {
                Login::Idle => div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child("Sign in so Review can list your pull requests and post your reviews.")
                    .child(div().flex().child(button(
                        t,
                        "sign-in",
                        ButtonKind::Primary,
                        "Sign in with GitHub",
                        "↵",
                        Event::SignIn,
                        on,
                    ))),
                Login::Starting => div().child("Starting the sign-in…"),
                Login::Code(code) => div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child("Enter this code on GitHub (it is on your clipboard):")
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .font_family(crate::diffview::mono())
                                    .text_size(crate::components::fs(22.))
                                    .text_color(rgb(t.colors.ink))
                                    .child(code.clone()),
                            )
                            .child(button(
                                t,
                                "device-page",
                                ButtonKind::Secondary,
                                "Open GitHub",
                                "↵",
                                Event::OpenDevicePage,
                                on,
                            )),
                    )
                    .child("Review continues by itself once you approve."),
                Login::Failed(e) => div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(rgb(t.colors.deletion))
                            .child(format!("Sign-in failed: {e}")),
                    )
                    .child(div().flex().child(button(
                        t,
                        "sign-in",
                        ButtonKind::Primary,
                        "Try again",
                        "↵",
                        Event::SignIn,
                        on,
                    ))),
            },
        ),
    };
    let agent = match &st.check {
        None => item(t, None, "Agent", div().child("Checking…")),
        Some(c) if c.agent_ok => item(
            t,
            Some(true),
            "Agent",
            div().child(format!(
                "Using {} for planning, notes and questions. Change it in Settings (⌘,).",
                crate::settings::agent_cmd()
            )),
        ),
        Some(c) if !c.agents.is_empty() => item(
            t,
            Some(false),
            "Agent",
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(format!(
                    "{} is not installed. These agents are:",
                    crate::settings::agent_cmd()
                ))
                .child(div().flex().flex_wrap().gap(px(8.)).children(c.agents.iter().enumerate().map(
                    |(i, &(name, cmd))| {
                        let on = on.clone();
                        let key = (i + 1).to_string();
                        components::button(t, ("use-agent", i), ButtonKind::Secondary, None, &format!("Use {name}"), Some(&key))
                            .on_click(move |_, _, cx| on(Event::UseAgent(cmd), cx))
                    },
                ))),
        ),
        Some(_) => item(
            t,
            Some(false),
            "Agent",
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child("The AI agent plans the review and answers questions. Install one (it uses your own account with that provider), then check again:")
                .children(INSTALL.iter().enumerate().map(|(i, (name, cmd))| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(div().w(px(96.)).child(name.to_string()))
                        .child(command(t, ("copy-agent", i), cmd, &(i + 1).to_string(), on))
                })),
        ),
    };
    let ready = st.check.as_ref().is_some_and(Check::all_good);
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(components::with_alpha(t.colors.sunken, 0xb3)))
        .child(
            div()
                .w(px(640.))
                .rounded(px(crate::settings::rr(14.)))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                .bg(rgba(t.colors.glass_strong))
                .shadow_lg()
                .p(px(22.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(
                    div()
                        .text_size(crate::components::fs(22.))
                        .font_weight(FontWeight::BOLD)
                        .child("Set up Review"),
                )
                .child(
                    div()
                        .text_size(crate::components::fs(14.))
                        .text_color(rgb(t.colors.muted))
                        .child("Two things and you are ready: a GitHub account and an AI agent."),
                )
                .child(github)
                .child(agent)
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(10.))
                        .child(button(
                            t,
                            "setup-recheck",
                            ButtonKind::Ghost,
                            "Check again",
                            "r",
                            Event::Recheck,
                            on,
                        ))
                        .child(button(
                            t,
                            "setup-close",
                            if ready {
                                ButtonKind::Primary
                            } else {
                                ButtonKind::Secondary
                            },
                            if ready { "Start reviewing" } else { "Later" },
                            if ready { "↵" } else { "esc" },
                            Event::Close,
                            on,
                        )),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_do_the_next_thing() {
        let mut st = State {
            check: Some(Check {
                gh: true,
                user: None,
                agent_ok: false,
                agents: vec![("omp", "omp acp"), ("Claude Code", "claude-code-acp")],
            }),
            login: Login::Idle,
        };
        assert_eq!(key(&st, "enter"), Some(Event::SignIn));
        assert_eq!(key(&st, "2"), Some(Event::UseAgent("claude-code-acp")));
        assert_eq!(key(&st, "3"), None);
        st.login = Login::Code("ABCD-1234".into());
        assert_eq!(key(&st, "enter"), Some(Event::OpenDevicePage));
        st.check.as_mut().unwrap().user = Some("me".into());
        assert_eq!(key(&st, "enter"), Some(Event::Close));
        assert_eq!(key(&st, "r"), Some(Event::Recheck));
        st.check.as_mut().unwrap().agents.clear();
        assert_eq!(key(&st, "1"), Some(Event::Copy(INSTALL[0].1.into())));
    }

    #[test]
    fn finds_the_device_code() {
        assert_eq!(
            device_code("! First copy your one-time code: AB12-CD34").as_deref(),
            Some("AB12-CD34")
        );
        assert_eq!(device_code("! First copy your one-time code: nope"), None);
        assert_eq!(device_code("Open this URL to continue"), None);
    }

    #[test]
    fn ready_needs_all_three() {
        let mut c = Check {
            gh: true,
            user: Some("me".into()),
            agent_ok: true,
            agents: Vec::new(),
        };
        assert!(c.all_good());
        c.user = None;
        assert!(!c.all_good());
    }
}
