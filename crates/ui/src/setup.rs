//! First-run setup (T-111): what a new user needs before the queue works —
//! the GitHub CLI, signed in, and an ACP agent — checked in the background,
//! shown as a short checklist with the fix for each missing piece. Signing
//! in runs `gh auth login --web`: the app shows the one-time code and opens
//! GitHub's device page.

use crate::components::{self, ButtonKind};
use gpui::{FontWeight, div, prelude::*, px, rgb, rgba};
use shell::Theme;
use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What the checks found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    /// `gh` runs.
    pub gh: bool,
    /// The GitHub login `gh` is signed in as.
    pub user: Option<String>,
    /// GitHub could not be reached, with `gh`'s message: the account is
    /// unknown, not missing, so signing in again would not help.
    pub offline: Option<String>,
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

/// The program a command starts, without its folder or flags:
/// `omp --mode acp` → `omp`, `/opt/x/bin/claude-code-acp` → `claude-code-acp`.
fn program_name(cmd: &str) -> &str {
    let prog = cmd.split_whitespace().next().unwrap_or(cmd);
    prog.rsplit(['/', '\\']).next().unwrap_or(prog)
}

/// The agent as a person reads it: the program and the model it runs,
/// `omp with ernie-5.5-flash-preview:free`, not the command line (T-205).
/// A provider prefix (`baidu/`) is left out; no `--model` reads as the
/// agent's default model.
fn agent_label(cmd: &str) -> String {
    let prog = program_name(cmd);
    match crate::settings::model_of(cmd) {
        Some(m) => format!("{prog} with {}", m.rsplit('/').next().unwrap_or(&m)),
        None => format!("{prog} with its default model"),
    }
}

/// Whether the configured agent's program is installed (T-167).
pub fn agent_installed() -> bool {
    program_found(&crate::settings::agent_cmd())
}

fn program_found(cmd: &str) -> bool {
    let Some(prog) = cmd.split_whitespace().next() else {
        return false;
    };
    shell::platform::find_program(prog, path().as_ref()).is_some()
}

/// Run the checks (blocking: a few `gh` calls; run it in the background).
pub fn run_checks() -> Check {
    let gh = program_found("gh");
    let out = gh
        .then(|| {
            shell::platform::command("gh")
                .args(["api", "user", "--jq", ".login"])
                .env("PATH", path())
                .stdin(Stdio::null())
                .output()
                .ok()
        })
        .flatten();
    let user = out
        .as_ref()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|u| !u.is_empty());
    let offline = out
        .as_ref()
        .filter(|o| !o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stderr).trim().to_string())
        .filter(|e| crate::queue::is_network_error(e));
    Check {
        offline,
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
        let child = shell::platform::command("gh")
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

/// Where the agent connection test stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Test {
    #[default]
    Idle,
    Running,
    Ok(String),
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub struct State {
    /// `None` until the first check is done; a recheck keeps the old one on
    /// screen.
    pub check: Option<Check>,
    pub login: Login,
    pub test: Test,
    /// When the checks in the background started; `None` when idle.
    pub checking_since: Option<Instant>,
    /// When the connection test started.
    pub testing_since: Option<Instant>,
}

impl State {
    /// Something runs in the background (the screen must keep repainting).
    pub fn busy(&self) -> bool {
        self.checking_since.is_some() || self.testing_since.is_some()
    }
}

/// What a click in the setup panel asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    SignIn,
    OpenDevicePage,
    Copy(String),
    UseAgent(&'static str),
    Recheck,
    TestAgent,
    Close,
}

pub type Handler = Rc<dyn Fn(Event, &mut gpui::App)>;

/// Commands that install an ACP agent, offered when none is installed.
/// The first is the default agent.
const INSTALL: &[(&str, &str)] = &[
    ("omp", "npm install -g @oh-my-pi/pi-coding-agent"),
    (
        "Claude Code",
        "npm install -g @zed-industries/claude-code-acp",
    ),
    ("Gemini", "npm install -g @google/gemini-cli"),
    ("Codex", "npm install -g @zed-industries/codex-acp"),
    ("OpenCode", "npm install -g opencode-ai"),
];

/// Start the configured agent and complete the ACP handshake: the proof that
/// it runs, not just that its program is on the PATH. Returns what the agent
/// calls itself ("omp 19.4.4"). Blocking: run it in the background.
/// The file that remembers which agent command last passed the test.
fn tested_file() -> Option<std::path::PathBuf> {
    Some(crate::session::app_support_dir()?.join("agent-tested"))
}

/// Whether the configured agent command already passed a connection test
/// here, so the launch check does not start the agent every time (T-189).
pub fn agent_tested() -> bool {
    let cmd = crate::settings::agent_cmd();
    tested_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .is_some_and(|saved| saved.trim() == cmd.trim())
}

/// Remember that the configured agent command passed the test.
pub fn mark_agent_tested() {
    if let Some(f) = tested_file() {
        let _ = std::fs::write(f, crate::settings::agent_cmd());
    }
}

pub fn test_agent() -> Result<String, String> {
    let cmd = crate::settings::agent_cmd();
    let cwd = std::env::temp_dir();
    let path = path();
    let (client, info) =
        agent::acp::AcpClient::spawn_within(&cmd, &cwd, Some(&path), Duration::from_secs(15))
            .map_err(|e| e.0)?;
    drop(client);
    let name = info["agentInfo"]["name"].as_str().unwrap_or("The agent");
    Ok(match info["agentInfo"]["version"].as_str() {
        Some(v) => format!("{name} {v}"),
        None => name.to_string(),
    })
}

/// What a key does in the checklist (T-113): `↵` the next thing to do,
/// `1`–`9` picks an agent (or copies its install command), `r` checks
/// again, `esc` / `q` closes.
pub fn key(st: &State, key: &str) -> Option<Event> {
    let check = st.check.as_ref();
    match key {
        "escape" | "q" => Some(Event::Close),
        "r" => Some(Event::Recheck),
        "t" if check.is_some_and(|c| c.agent_ok) => Some(Event::TestAgent),
        "enter" => Some(match (check, &st.login) {
            (Some(c), _) if !c.gh => Event::Copy(INSTALL_GH.into()),
            (Some(c), _) if c.offline.is_some() => Event::Recheck,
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

const INSTALL_GH: &str = shell::platform::INSTALL_GH;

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

fn command(
    t: &Theme,
    id: (&'static str, usize),
    cmd: &str,
    key: Option<&str>,
    on: &Handler,
) -> gpui::Div {
    let on = on.clone();
    let text = cmd.to_string();
    // One line at any width: a command too long for it ends in "…" (Copy
    // still copies all of it), so every row of the list looks the same.
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap_x(px(8.))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .px(px(8.))
                .py(px(3.))
                .rounded(px(crate::settings::rr(6.)))
                .bg(rgba(t.colors.glass_hover))
                .font_family(crate::diffview::mono())
                .text_size(crate::components::fs(13.))
                .whitespace_nowrap()
                .child(cmd.to_string()),
        )
        .child(
            div()
                .id(id)
                .flex_none()
                .cursor_pointer()
                .text_size(crate::components::fs(13.))
                .text_color(rgb(t.colors.brand))
                .on_click(move |_, _, cx| on(Event::Copy(text.clone()), cx))
                .child("Copy"),
        )
        .children(key.map(|k| components::keycap(t, k.to_string())))
}

fn item(
    t: &Theme,
    ok: Option<bool>,
    wait: &'static str,
    title: &str,
    body: gpui::Div,
) -> gpui::Div {
    let (mark, color) = match ok {
        Some(true) => ("✓", t.colors.success),
        Some(false) => ("✕", t.colors.deletion),
        None => (wait, t.colors.muted),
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
    let wait = if st.check.is_none() || st.checking_since.is_some() {
        components::spinner()
    } else {
        "…"
    };
    let github = match &st.check {
        None => item(t, None, wait, "GitHub", div().child("Checking…")),
        Some(c) if !c.gh => item(
            t,
            Some(false),
            wait,
            "GitHub CLI",
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    "Review talks to GitHub through the GitHub CLI. Install it, then check again:",
                )
                .child(command(t, ("copy-gh", 0), INSTALL_GH, Some("↵"), on)),
        ),
        Some(Check {
            offline: Some(e), ..
        }) => item(
            t,
            Some(false),
            wait,
            "GitHub",
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child("GitHub is unreachable. Check the internet connection, then check again.")
                .child(
                    div()
                        .text_size(crate::components::fs(12.))
                        .text_color(rgb(t.colors.faint))
                        .child(e.lines().next().unwrap_or_default().to_string()),
                ),
        ),
        Some(Check { user: Some(u), .. }) => item(
            t,
            Some(true),
            wait,
            "GitHub",
            div().child(format!("Signed in as {u}")),
        ),
        Some(_) => item(
            t,
            Some(false),
            wait,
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
                Login::Starting => {
                    div().child(format!("{} Starting the sign-in…", components::spinner()))
                }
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
                                ButtonKind::Card,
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
    let cmd_now = crate::settings::agent_cmd();
    let agent = match &st.check {
        None => item(t, None, wait, "Agent", div().child("Checking…")),
        Some(c) if c.agent_ok => item(
            t,
            Some(!matches!(st.test, Test::Failed(_))),
            wait,
            "Agent",
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(format!(
                    "{} plans the review, writes notes and answers questions. Change it in \
                     Settings ({}).",
                    agent_label(&cmd_now),
                    shell::platform::key_text("⌘,")
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(12.))
                        .gap_y(px(6.))
                        .child(button(
                            t,
                            "test-agent",
                            ButtonKind::Card,
                            if st.test == Test::Running {
                                "Testing…"
                            } else {
                                "Test connection"
                            },
                            "t",
                            Event::TestAgent,
                            on,
                        ))
                        .child(match &st.test {
                            Test::Idle => div(),
                            Test::Running => div()
                                .child(format!("{} Starting the agent…", components::spinner())),
                            Test::Ok(name) => div()
                                .text_color(rgb(t.colors.success))
                                .child(format!("✓ Connected: {name}")),
                            Test::Failed(e) => div()
                                .min_w_0()
                                .text_color(rgb(t.colors.deletion))
                                .child(format!("✕ {}", crate::ask::tidy_error(e))),
                        }),
                ),
        ),
        Some(c) => {
            let installed = !c.agents.is_empty();
            let keyed_install = !installed;
            item(
                t,
                Some(false),
                wait,
                "Agent",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    // The program's name only: the full command (model flags,
                    // maybe a key) says nothing to someone who never set it.
                    .child(format!(
                        "{} is not installed on this computer.",
                        program_name(&cmd_now)
                    ))
                    .when(installed, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child("Installed here, use one:")
                                .child(div().flex().flex_wrap().gap(px(8.)).children(
                                    c.agents.iter().enumerate().map(|(i, &(name, cmd))| {
                                        let on = on.clone();
                                        let key = (i + 1).to_string();
                                        components::button(
                                            t,
                                            ("use-agent", i),
                                            ButtonKind::Card,
                                            None,
                                            &format!("Use {name}"),
                                            Some(&key),
                                        )
                                        .on_click(move |_, _, cx| on(Event::UseAgent(cmd), cx))
                                    }),
                                )),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                "Or install one (it uses your own account with that provider), \
                                 then check again:",
                            )
                            .children(INSTALL.iter().enumerate().map(|(i, (name, cmd))| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_x(px(10.))
                                    .child(
                                        div()
                                            .w(px(104.))
                                            .flex_none()
                                            .text_size(crate::components::fs(13.))
                                            .text_color(rgb(t.colors.ink))
                                            .child(name.to_string()),
                                    )
                                    .child(command(
                                        t,
                                        ("copy-agent", i),
                                        cmd,
                                        keyed_install.then(|| (i + 1).to_string()).as_deref(),
                                        on,
                                    ))
                            })),
                    )
                    .child(div().text_size(crate::components::fs(13.)).child(format!(
                        "Installed, but Review does not see it? Put its full path in \
                                 Settings ({}) and test it here.",
                        shell::platform::key_text("⌘,")
                    ))),
            )
        }
    };
    // An agent that is installed but failed its test is not ready either.
    let ready =
        st.check.as_ref().is_some_and(Check::all_good) && !matches!(st.test, Test::Failed(_));
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        // The screen behind is dimmed and out of reach: no hover, no click.
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(components::with_alpha(t.colors.sunken, 0xb3)))
        .child(
            div()
                .id("setup-card")
                .w(px(640.))
                .max_w_full()
                .max_h_full()
                .overflow_y_scroll()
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
                            ButtonKind::Secondary,
                            &if st.checking_since.is_some() {
                                format!("{} Checking…", components::spinner())
                            } else {
                                "Check again".to_string()
                            },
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
    fn unreachable_github_asks_to_check_again_not_to_sign_in() {
        let st = State {
            check: Some(Check {
                gh: true,
                offline: Some("dial tcp 140.82.121.4:443: i/o timeout".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(key(&st, "enter"), Some(Event::Recheck));
    }

    #[test]
    fn the_agent_reads_as_program_and_model() {
        assert_eq!(
            agent_label("omp --mode acp --model baidu/ernie-5.5-flash-preview:free"),
            "omp with ernie-5.5-flash-preview:free"
        );
        assert_eq!(agent_label("omp --mode acp"), "omp with its default model");
        assert_eq!(
            agent_label("claude-code-acp --model=sonnet"),
            "claude-code-acp with sonnet"
        );
    }

    #[test]
    fn the_message_names_the_program_not_the_command() {
        assert_eq!(program_name("omp --mode acp --model x/y:free"), "omp");
        assert_eq!(program_name("/opt/bin/claude-code-acp"), "claude-code-acp");
        assert_eq!(program_name("C:\\tools\\agent.exe --acp"), "agent.exe");
        assert_eq!(program_name("gemini"), "gemini");
    }

    #[test]
    fn keys_do_the_next_thing() {
        let mut st = State {
            check: Some(Check {
                gh: true,
                user: None,
                offline: None,
                agent_ok: false,
                agents: vec![("omp", "omp acp"), ("Claude Code", "claude-code-acp")],
            }),
            login: Login::Idle,
            ..State::default()
        };
        assert_eq!(key(&st, "t"), None);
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
    fn test_key_needs_a_found_agent() {
        let mut st = State {
            check: Some(Check {
                gh: true,
                user: Some("me".into()),
                offline: None,
                agent_ok: true,
                agents: Vec::new(),
            }),
            ..State::default()
        };
        assert_eq!(key(&st, "t"), Some(Event::TestAgent));
        st.check.as_mut().unwrap().agent_ok = false;
        assert_eq!(key(&st, "t"), None);
        assert!(!st.busy());
        st.testing_since = Some(Instant::now());
        assert!(st.busy());
    }

    #[test]
    fn install_list_starts_with_the_default_agent() {
        assert_eq!(INSTALL[0].0, "omp");
        assert!(INSTALL.iter().any(|(n, _)| *n == "OpenCode"));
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
            offline: None,
            agent_ok: true,
            agents: Vec::new(),
        };
        assert!(c.all_good());
        c.user = None;
        assert!(!c.all_good());
    }
}
