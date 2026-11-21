//! Talks to the real agent (`REVIEW_AGENT_CMD`, default omp). Costs tokens.
//! `cargo test -p agent --test live_agent -- --ignored --nocapture`

use agent::acp::{AcpClient, Update, agent_cmd, login_path};
use std::path::Path;

#[test]
#[ignore = "starts the real agent and spends tokens"]
fn the_agent_answers_a_question_about_this_repo() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let client = AcpClient::spawn(&agent_cmd(), &repo, login_path().as_deref()).expect("spawn");
    let session = client.new_session(&repo).expect("session");
    let mut text = String::new();
    let mut tools = 0;
    let stop = client
        .prompt(
            &session,
            "Without changing anything, how many crates are in crates/? Reply with just the number.",
            |u| match u {
                Update::Text(t) => text.push_str(&t),
                Update::Tool { title, .. } => {
                    tools += 1;
                    println!("tool: {title}");
                }
                _ => {}
            },
        )
        .expect("prompt");
    println!("stop={stop} tools={tools} answer={text:?}");
    assert_eq!(stop, "end_turn");
    assert!(text.contains('6'), "{text}");
}
