//! A minimal Agent Client Protocol client (T-070): JSON-RPC 2.0, one message
//! per line, over an agent subprocess's stdio (`omp --mode acp`,
//! `opencode acp`, …).
//!
//! The client is synchronous: a reader thread routes responses to whoever
//! waits on their id and `session/update` notifications to the running
//! prompt. Requests from the agent are answered so it never stalls:
//! permission prompts allow reads and refuse edits, file-system and terminal
//! calls are refused (the client advertises neither).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::AgentError;

/// The agent the app starts unless `REVIEW_AGENT_CMD` names another ACP
/// agent (`opencode acp`, …). The user picked omp (2026-11-27).
pub const DEFAULT_AGENT_CMD: &str = "omp --mode acp";

/// The command to start the agent with.
pub fn agent_cmd() -> String {
    std::env::var("REVIEW_AGENT_CMD").unwrap_or_else(|_| DEFAULT_AGENT_CMD.to_string())
}

/// `PATH` as the user's login shell sets it. An app started from Finder or
/// the Dock gets a minimal `PATH` without `~/.local/bin`, Homebrew and the like.
pub fn login_path() -> Option<String> {
    // Windows apps get the full user PATH from Explorer; there is no login shell.
    if cfg!(windows) {
        return None;
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let out = shell::platform::command(shell)
        .args(["-lc", "printf %s \"$PATH\""])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let login = String::from_utf8(out.stdout).ok()?;
    if login.trim().is_empty() {
        return None;
    }
    // A login shell skips `~/.bashrc` and `~/.zshrc`, where installers often
    // add `~/.local/bin`: keep what this app was started with as well.
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&login).collect();
    if let Some(own) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&own) {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    std::env::join_paths(dirs)
        .ok()
        .and_then(|p| p.into_string().ok())
}

/// One thing the agent reported while answering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    /// A piece of the answer text.
    Text(String),
    /// A piece of the agent's visible reasoning.
    Thought(String),
    /// A tool call started: `read: src/a.rs`.
    Tool {
        id: String,
        title: String,
        kind: String,
    },
    /// A tool call finished (`ok` = completed, not failed).
    ToolDone { id: String, ok: bool },
}

/// Decode a `session/update` notification's params.
pub fn parse_update(params: &Value) -> Option<Update> {
    let u = params.get("update")?;
    let text = |v: &Value| {
        v.get("content")
            .and_then(|c| c.get("text"))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let s = |k: &str| u.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match u.get("sessionUpdate")?.as_str()? {
        "agent_message_chunk" => text(u).map(Update::Text),
        "agent_thought_chunk" => text(u).map(Update::Thought),
        "tool_call" => Some(Update::Tool {
            id: s("toolCallId"),
            title: s("title"),
            kind: s("kind"),
        }),
        "tool_call_update" => match u.get("status").and_then(Value::as_str) {
            Some("completed") => Some(Update::ToolDone {
                id: s("toolCallId"),
                ok: true,
            }),
            Some("failed") => Some(Update::ToolDone {
                id: s("toolCallId"),
                ok: false,
            }),
            _ => None,
        },
        _ => None,
    }
}

/// The answer to `session/request_permission`: reviewing reads, so allow
/// read-like tools once and refuse anything that edits, deletes or runs.
pub fn permission_outcome(params: &Value) -> Value {
    let kind = params
        .get("toolCall")
        .and_then(|t| t.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("other");
    let reading = matches!(kind, "read" | "search" | "fetch" | "think");
    let want = if reading { "allow_once" } else { "reject_once" };
    let options = params
        .get("options")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let pick = options
        .iter()
        .find(|o| o.get("kind").and_then(Value::as_str) == Some(want))
        .and_then(|o| o.get("optionId").and_then(Value::as_str));
    match pick {
        Some(id) => json!({ "outcome": { "outcome": "selected", "optionId": id } }),
        None => json!({ "outcome": { "outcome": "cancelled" } }),
    }
}

enum Event {
    Update(Update),
    Response(Result<Value, String>),
}

type Pending = Arc<Mutex<HashMap<u64, Sender<Event>>>>;
/// Where each session's `session/update` notifications go while one of its
/// prompts runs (review 2026-12-06, CQ-5: one slot for all sessions mixed
/// two answers that ran at once).
type Updates = Arc<Mutex<HashMap<String, Sender<Event>>>>;

/// The longest line read from the agent; a longer one is skipped whole.
const MAX_LINE: u64 = 16 << 20;

/// The next line of `r` without its newline: `None` at the end, an empty
/// line for one longer than `MAX_LINE` (it is read past, not kept).
fn next_line<R: BufRead>(r: &mut R) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let n = std::io::Read::take(&mut *r, MAX_LINE)
        .read_until(b'\n', &mut buf)
        .ok()?;
    if n == 0 {
        return None;
    }
    if buf.last() != Some(&b'\n') && n as u64 == MAX_LINE {
        // Too long: drop the rest of it in pieces.
        loop {
            let mut rest = Vec::new();
            match std::io::Read::take(&mut *r, MAX_LINE).read_until(b'\n', &mut rest) {
                Ok(0) => return None,
                Ok(_) if rest.last() == Some(&b'\n') => return Some(Vec::new()),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }
    Some(buf)
}

/// A running agent and its stdio.
pub struct AcpClient {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    next_id: AtomicU64,
    pending: Pending,
    /// Where `session/update` notifications go while a prompt runs.
    updates: Updates,
}

fn send_line(stdin: &Mutex<ChildStdin>, msg: &Value) -> Result<(), AgentError> {
    let mut w = stdin
        .lock()
        .map_err(|_| AgentError("stdin poisoned".into()))?;
    writeln!(w, "{msg}")
        .and_then(|_| w.flush())
        .map_err(|e| AgentError(format!("agent stdin: {e}")))
}

impl AcpClient {
    /// Start `cmd` (run by `/bin/sh -c`, `cmd /C` on Windows, with `path` as `PATH` when given)
    /// in `cwd` and complete the `initialize` handshake.
    pub fn spawn(cmd: &str, cwd: &Path, path: Option<&str>) -> Result<Self, AgentError> {
        Self::spawn_within(cmd, cwd, path, Duration::from_secs(60)).map(|(client, _)| client)
    }

    /// Start `cmd`, complete the handshake within `timeout` and return the
    /// agent's `initialize` answer too (its name and version are in
    /// `agentInfo`). The Setup screen's "Test connection" uses it.
    pub fn spawn_within(
        cmd: &str,
        cwd: &Path,
        path: Option<&str>,
        timeout: Duration,
    ) -> Result<(Self, Value), AgentError> {
        let mut command = shell::platform::shell_command(cmd);
        command
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(p) = path {
            command.env("PATH", p);
        }
        let mut child = command
            .spawn()
            .map_err(|e| AgentError(format!("could not start `{cmd}`: {e}")))?;
        let stdin = Arc::new(Mutex::new(child.stdin.take().expect("piped stdin")));
        let stdout = child.stdout.take().expect("piped stdout");
        let pending: Pending = Arc::default();
        let updates: Updates = Arc::default();
        {
            let (pending, updates, stdin) = (pending.clone(), updates.clone(), stdin.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                while let Some(line) = next_line(&mut reader) {
                    let Ok(msg) = serde_json::from_slice::<Value>(&line) else {
                        continue;
                    };
                    route(&msg, &pending, &updates, &stdin);
                }
                // The agent went away: fail everyone still waiting.
                for (_, tx) in pending
                    .lock()
                    .map(|mut p| p.drain().collect::<Vec<_>>())
                    .unwrap_or_default()
                {
                    let _ = tx.send(Event::Response(Err("the agent exited".into())));
                }
            });
        }
        let client = Self {
            child,
            stdin,
            next_id: AtomicU64::new(0),
            pending,
            updates,
        };
        // An agent that is missing or not logged in dies before answering.
        let explain = |e: AgentError| {
            AgentError(format!(
                "`{cmd}` did not start as an ACP agent ({}). Is it installed? Set \"agent_cmd\" in settings.json.",
                e.0
            ))
        };
        let info = client
            .request(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": {
                        "fs": { "readTextFile": false, "writeTextFile": false },
                        "terminal": false
                    }
                }),
                timeout,
            )
            .map_err(explain)?;
        Ok((client, info))
    }

    fn send_request(
        &self,
        method: &str,
        params: Value,
        tx: Sender<Event>,
    ) -> Result<u64, AgentError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        self.pending
            .lock()
            .map_err(|_| AgentError("pending poisoned".into()))?
            .insert(id, tx);
        send_line(
            &self.stdin,
            &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
        )?;
        Ok(id)
    }

    /// Send a request and wait for its result.
    pub fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, AgentError> {
        let (tx, rx) = mpsc::channel();
        self.send_request(method, params, tx)?;
        // One deadline for the whole request: updates do not extend it.
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match rx.recv_timeout(left) {
                Ok(Event::Response(r)) => return r.map_err(AgentError),
                Ok(Event::Update(_)) => {}
                Err(_) => return Err(AgentError(format!("`{method}` timed out"))),
            }
        }
    }

    /// Open a session rooted at `cwd`; returns its id.
    pub fn new_session(&self, cwd: &Path) -> Result<String, AgentError> {
        let r = self.request(
            "session/new",
            json!({ "cwd": cwd.to_string_lossy(), "mcpServers": [] }),
            Duration::from_secs(120),
        )?;
        r.get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| AgentError("session/new without a sessionId".into()))
    }

    /// Ask `text` in `session`, calling `on` for every update as it streams.
    /// Returns the stop reason (`end_turn`, `cancelled`, …).
    pub fn prompt(
        &self,
        session: &str,
        text: &str,
        mut on: impl FnMut(Update),
    ) -> Result<String, AgentError> {
        let (tx, rx): (Sender<Event>, Receiver<Event>) = mpsc::channel();
        self.updates
            .lock()
            .map_err(|_| AgentError("updates poisoned".into()))?
            .insert(session.to_string(), tx.clone());
        self.send_request(
            "session/prompt",
            json!({ "sessionId": session, "prompt": [{ "type": "text", "text": text }] }),
            tx,
        )?;
        let result = loop {
            match rx.recv() {
                Ok(Event::Update(u)) => on(u),
                Ok(Event::Response(r)) => break r.map_err(AgentError),
                Err(_) => break Err(AgentError("the agent exited".into())),
            }
        };
        if let Ok(mut u) = self.updates.lock() {
            u.remove(session);
        }
        let r = result?;
        Ok(r.get("stopReason")
            .and_then(Value::as_str)
            .unwrap_or("end_turn")
            .to_string())
    }

    /// Ask the agent to stop the running prompt (it then answers `cancelled`).
    pub fn cancel(&self, session: &str) -> Result<(), AgentError> {
        send_line(
            &self.stdin,
            &json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session } }),
        )
    }

    /// A handle that can cancel from another thread while `prompt` blocks.
    pub fn canceller(&self, session: &str) -> Canceller {
        Canceller {
            stdin: self.stdin.clone(),
            session: session.to_string(),
        }
    }
}

/// Cancels a session's running prompt from any thread.
#[derive(Clone)]
pub struct Canceller {
    stdin: Arc<Mutex<ChildStdin>>,
    session: String,
}

impl Canceller {
    pub fn cancel(&self) {
        let _ = send_line(
            &self.stdin,
            &json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": self.session } }),
        );
    }
}

impl Drop for AcpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Deliver one incoming message: a response, a notification, or a request
/// from the agent (answered here).
fn route(
    msg: &Value,
    pending: &Pending,
    updates: &Mutex<HashMap<String, Sender<Event>>>,
    stdin: &Mutex<ChildStdin>,
) {
    let id = msg.get("id");
    let method = msg.get("method").and_then(Value::as_str);
    match (id, method) {
        // A response to one of our requests.
        (Some(id), None) => {
            let Some(id) = id.as_u64() else { return };
            let Some(tx) = pending.lock().ok().and_then(|mut p| p.remove(&id)) else {
                return;
            };
            let result = match (msg.get("result"), msg.get("error")) {
                (_, Some(e)) => Err(e
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("agent error")
                    .to_string()),
                (Some(r), None) => Ok(r.clone()),
                (None, None) => Ok(Value::Null),
            };
            let _ = tx.send(Event::Response(result));
        }
        // A notification.
        (None, Some("session/update")) => {
            let params = msg.get("params");
            let session = params
                .and_then(|p| p.get("sessionId"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if let Some(u) = params.and_then(parse_update)
                && let Some(tx) = updates.lock().ok().and_then(|u| u.get(session).cloned())
            {
                let _ = tx.send(Event::Update(u));
            }
        }
        // A request from the agent: always answer.
        (Some(id), Some(m)) => {
            let reply = if m == "session/request_permission" {
                let params = msg.get("params").cloned().unwrap_or(Value::Null);
                json!({ "jsonrpc": "2.0", "id": id, "result": permission_outcome(&params) })
            } else {
                json!({ "jsonrpc": "2.0", "id": id,
                        "error": { "code": -32601, "message": format!("{m} is not supported") } })
            };
            let _ = send_line(stdin, &reply);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_decode_text_tools_and_completions() {
        let u = |v: Value| parse_update(&json!({ "sessionId": "s", "update": v }));
        assert_eq!(
            u(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hi"}})),
            Some(Update::Text("Hi".into()))
        );
        assert_eq!(
            u(
                json!({"sessionUpdate":"tool_call","toolCallId":"t1","title":"read: a.rs","kind":"read"})
            ),
            Some(Update::Tool {
                id: "t1".into(),
                title: "read: a.rs".into(),
                kind: "read".into()
            })
        );
        assert_eq!(
            u(json!({"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"failed"})),
            Some(Update::ToolDone {
                id: "t1".into(),
                ok: false
            })
        );
        assert_eq!(
            u(json!({"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"in_progress"})),
            None
        );
        assert_eq!(u(json!({"sessionUpdate":"usage_update","used":1})), None);
    }

    #[test]
    fn permissions_allow_reads_and_refuse_edits() {
        let options = json!([
            {"optionId":"a","kind":"allow_once","name":"Allow"},
            {"optionId":"r","kind":"reject_once","name":"Reject"}
        ]);
        let ask = |kind: &str| {
            permission_outcome(&json!({"toolCall":{"kind":kind},"options":options}))["outcome"]
                ["optionId"]
                .clone()
        };
        assert_eq!(ask("read"), json!("a"));
        assert_eq!(ask("edit"), json!("r"));
        assert_eq!(ask("execute"), json!("r"));
    }

    /// A scripted agent: answers initialize, session/new, then streams a
    /// prompt with a permission request in the middle.
    const FAKE: &str = r#"
read l; echo '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":1}}'
read l; echo '{"jsonrpc":"2.0","id":1,"result":{"sessionId":"s1"}}'
read l
echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hel"}}}}'
echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"other","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"NOT MINE"}}}}'
echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","toolCallId":"t","title":"read: a.rs","kind":"read"}}}'
echo '{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{"toolCall":{"kind":"edit"},"options":[{"optionId":"ok","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}]}}'
read answer
case "$answer" in *'"optionId":"no"'*) verdict=refused ;; *) verdict=allowed ;; esac
echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"lo '"$verdict"'"}}}}'
echo '{"jsonrpc":"2.0","id":2,"result":{"stopReason":"end_turn"}}'
read l
"#;

    #[cfg(unix)] // the fake agent is a shell script
    #[test]
    fn a_scripted_agent_streams_an_answer_and_gets_its_permission_answered() {
        let cmd = format!("sh -c '{}'", FAKE.replace('\'', r"'\''"));
        let client = AcpClient::spawn(&cmd, Path::new("."), None).unwrap();
        let session = client.new_session(Path::new(".")).unwrap();
        assert_eq!(session, "s1");
        let mut got = Vec::new();
        let stop = client.prompt(&session, "hi", |u| got.push(u)).unwrap();
        assert_eq!(stop, "end_turn");
        assert_eq!(
            got,
            vec![
                Update::Text("Hel".into()),
                Update::Tool {
                    id: "t".into(),
                    title: "read: a.rs".into(),
                    kind: "read".into()
                },
                Update::Text("lo refused".into()),
            ]
        );
    }

    #[test]
    fn an_overlong_line_is_skipped_and_reading_goes_on() {
        let long = "x".repeat(MAX_LINE as usize + 10);
        let input = format!("first\n{long}\nlast\n");
        let mut r = std::io::Cursor::new(input.into_bytes());
        assert_eq!(next_line(&mut r).as_deref(), Some(&b"first\n"[..]));
        assert_eq!(next_line(&mut r).as_deref(), Some(&b""[..]));
        assert_eq!(next_line(&mut r).as_deref(), Some(&b"last\n"[..]));
        assert_eq!(next_line(&mut r), None);
    }

    #[test]
    fn a_missing_agent_is_an_error_not_a_hang() {
        let err = AcpClient::spawn("exit 3", Path::new("."), None)
            .err()
            .unwrap();
        assert!(
            err.0.contains("exited") || err.0.contains("timed out"),
            "{err}"
        );
    }
}
