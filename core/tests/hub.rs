//! The hub and a whole hook connection: what is held, what is answered at once, and what reaches the hook.

use perchwin_core::hub::{AnswerError, Decision, Hub, Mode, OpenTarget, ALERT_MS};
use perchwin_core::live::Kind as Live;
use perchwin_core::server::{read_answer, serve};
use perchwin_core::wire::Request;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;

/// A Claude app session list with one session in it, laid out as on a Mac (account/org/local_<id>.json).
fn app_list(dir: &Path, cli: &str) -> PathBuf {
    let root = dir.join("claude-code-sessions");
    let org = root.join("acct").join("org");
    std::fs::create_dir_all(&org).unwrap();
    std::fs::write(
        org.join("local_abc.json"),
        json!({"sessionId": "local_abc", "cliSessionId": cli, "title": "Fix the hero", "cwd": r"C:\Users\felix\site"}).to_string(),
    )
    .unwrap();
    root
}

fn req(event: &str, body: Value) -> Request {
    Request { agent: "claude".into(), event: event.into(), pid: Some(42), entrypoint: None, body: body.to_string() }
}

fn bash(session: &str) -> Value {
    json!({"session_id": session, "cwd": r"C:\Users\felix\site", "tool_name": "Bash", "tool_input": {"command": "npm test"}})
}

#[test]
fn an_app_sessions_request_is_held_and_answered() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let Decision::Hold { ask_id, mut answer } = hub.on_request(&req("PermissionRequest", bash("s1")), 1_000) else { panic!("not held") };

    let snap = hub.snapshot(1_000);
    assert_eq!(snap.mode, Mode::Alert);
    let item = &snap.items[0];
    assert_eq!(item.title, "Fix the hero");
    assert_eq!(item.status, Live::Asking);
    assert!(item.ask.as_ref().unwrap().answerable);
    assert!(item.in_app);

    assert_eq!(hub.answer(&ask_id, "maybe", 2_000), Err(AnswerError::BadChoice));
    hub.answer(&ask_id, "allow", 2_000).unwrap();
    let body: Value = serde_json::from_slice(&answer.try_recv().unwrap()).unwrap();
    assert_eq!(body["hookSpecificOutput"]["decision"]["behavior"], "allow");
    assert_eq!(hub.snapshot(2_000).mode, Mode::Hidden);
    assert_eq!(hub.answer(&ask_id, "allow", 2_000), Err(AnswerError::Unknown));
    assert_eq!(hub.open_target("s1"), Some(OpenTarget::Link("claude://code/continue?session=local_abc".into())));
}

#[test]
fn a_terminal_sessions_request_is_never_held() {
    // Held, a terminal session's prompt would wait for PerchWin: it is answered at once with no decision, and shown read-only.
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "someone-else")]);
    let Decision::Respond(body) = hub.on_request(&req("PermissionRequest", bash("term")), 1_000) else { panic!("held") };
    assert!(body.is_empty());
    let snap = hub.snapshot(1_000);
    assert!(!snap.items[0].ask.as_ref().unwrap().answerable);
    assert_eq!(hub.open_target("term"), Some(OpenTarget::Folder(r"C:\Users\felix\site".into())));
}

#[test]
fn without_the_apps_list_the_entrypoint_decides() {
    let mut hub = Hub::new(vec![PathBuf::from("/nowhere/at/all")]);
    let mut r = req("PermissionRequest", bash("s1"));
    assert!(matches!(hub.on_request(&r, 1), Decision::Respond(_)));
    r.entrypoint = Some("claude-desktop".into());
    assert!(matches!(hub.on_request(&r, 2), Decision::Hold { .. }));
}

#[test]
fn an_answer_after_the_hook_went_away_is_too_late() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let Decision::Hold { ask_id, answer } = hub.on_request(&req("PermissionRequest", bash("s1")), 1) else { panic!() };
    drop(answer);
    assert_eq!(hub.answer(&ask_id, "deny", 2), Err(AnswerError::TooLate));
    assert_eq!(hub.snapshot(2).items.len(), 0);
}

#[test]
fn a_finish_shows_for_a_while_then_goes() {
    let mut hub = Hub::new(vec![]);
    hub.on_request(&req("Stop", json!({"session_id": "s1", "cwd": "/work/site", "last_assistant_message": "**Done.** The build passes."})), 1_000);
    let snap = hub.snapshot(1_000);
    assert_eq!(snap.mode, Mode::Alert);
    assert_eq!(snap.items[0].title, "site");
    assert_eq!(snap.items[0].text, "Claude finished");
    assert_eq!(snap.items[0].outcome.as_deref(), Some("Done. The build passes."));
    assert!(!hub.expire(1_000 + ALERT_MS - 1));
    assert!(hub.expire(1_000 + ALERT_MS));
    assert_eq!(hub.snapshot(1_000 + ALERT_MS).mode, Mode::Hidden);
    hub.list_open = true;
    assert_eq!(hub.snapshot(1_000 + ALERT_MS).items.len(), 1);
}

#[test]
fn what_needs_you_comes_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "asking")]);
    hub.on_request(&req("PermissionRequest", bash("asking")), 1);
    hub.on_request(&req("Stop", json!({"session_id": "newer"})), 5);
    let items = hub.snapshot(5).items;
    assert_eq!(items.iter().map(|i| i.session_id.as_str()).collect::<Vec<_>>(), ["asking", "newer"]);
}

#[test]
fn unknown_agents_and_events_get_no_decision() {
    let mut hub = Hub::new(vec![]);
    let mut r = req("Stop", json!({"session_id": "s"}));
    r.agent = "nobody".into();
    assert!(matches!(hub.on_request(&r, 1), Decision::Respond(b) if b.is_empty()));
    assert!(matches!(hub.on_request(&req("Bogus", json!({"session_id": "s"})), 1), Decision::Respond(b) if b.is_empty()));
    assert!(hub.snapshot(1).items.is_empty());
}

// The whole connection, the way the hook and the pipe talk.

fn shared(hub: Hub) -> (Arc<Mutex<Hub>>, Arc<dyn Fn() + Send + Sync>) {
    (Arc::new(Mutex::new(hub)), Arc::new(|| {}))
}

#[tokio::test]
async fn a_held_request_reaches_the_hook_when_you_answer() {
    let dir = tempfile::tempdir().unwrap();
    let (hub, changed) = shared(Hub::new(vec![app_list(dir.path(), "s1")]));
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(serve(server, hub.clone(), changed));
    client.write_all(&req("PermissionRequest", bash("s1")).to_line()).await.unwrap();

    // Wait for the request to be held, then answer it as the card would.
    let ask_id = loop {
        let id = hub.lock().unwrap().snapshot(0).items.first().and_then(|i| i.ask.as_ref().map(|a| a.id.clone()));
        if let Some(id) = id {
            break id;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    };
    hub.lock().unwrap().answer(&ask_id, "deny", 0).unwrap();
    let body: Value = serde_json::from_slice(&read_answer(&mut client).await).unwrap();
    assert_eq!(body["hookSpecificOutput"]["decision"]["behavior"], "deny");
    drop(client);
    task.await.unwrap();
}

#[tokio::test]
async fn a_hook_that_goes_away_settles_its_request() {
    let dir = tempfile::tempdir().unwrap();
    let (hub, changed) = shared(Hub::new(vec![app_list(dir.path(), "s1")]));
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(serve(server, hub.clone(), changed));
    client.write_all(&req("PermissionRequest", bash("s1")).to_line()).await.unwrap();
    while hub.lock().unwrap().snapshot(0).items.is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    drop(client); // the Claude app answered, and ended the hook
    task.await.unwrap();
    let snap = hub.lock().unwrap().snapshot(0);
    assert_eq!(snap.items.len(), 0, "the card no longer offers it");
}

#[tokio::test]
async fn a_status_hook_is_answered_at_once_with_nothing() {
    let (hub, changed) = shared(Hub::new(vec![]));
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(serve(server, hub.clone(), changed));
    client.write_all(&req("UserPromptSubmit", json!({"session_id": "s1"})).to_line()).await.unwrap();
    assert!(read_answer(&mut client).await.is_empty());
    drop(client);
    task.await.unwrap();
    assert_eq!(hub.lock().unwrap().sessions().next().unwrap().live.kind, Live::Working);
}
