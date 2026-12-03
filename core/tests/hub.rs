//! The hub and a whole hook connection: what is held, what is answered at once, and what reaches the hook.

use perchwin_core::hub::{AnswerError, Decision, Hub, Mode, OpenTarget, ALERT_MS, MAX_TYPED};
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

fn question(session: &str) -> Value {
    json!({"session_id": session, "cwd": r"C:\Users\felix\site", "tool_name": "AskUserQuestion", "tool_input": {"questions": [
        {"question": "Which database?", "header": "DB", "multiSelect": false,
         "options": [{"label": "Postgres", "description": ""}, {"label": "SQLite", "description": ""}]}]}})
}

#[test]
fn a_typed_answer_goes_back_as_the_questions_answer() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let Decision::Hold { ask_id, mut answer } = hub.on_request(&req("PermissionRequest", question("s1")), 1_000) else { panic!("not held") };

    hub.answer_text(&ask_id, "  DuckDB, it is all reads  \n", 2_000).unwrap();
    let body: Value = serde_json::from_slice(&answer.try_recv().unwrap()).unwrap();
    let decision = &body["hookSpecificOutput"]["decision"];
    assert_eq!(body["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
    assert_eq!(decision["behavior"], "allow");
    assert_eq!(decision["updatedInput"]["answers"]["Which database?"], "DuckDB, it is all reads");
    // The rest of the tool's input goes back as it came.
    assert_eq!(decision["updatedInput"]["questions"][0]["header"], "DB");
    assert_eq!(hub.snapshot(2_000).mode, Mode::Hidden);
    assert_eq!(hub.answer_text(&ask_id, "again", 2_000), Err(AnswerError::Unknown));
}

#[test]
fn typing_allow_or_deny_is_an_answer_not_a_decision() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let Decision::Hold { ask_id, mut answer } = hub.on_request(&req("PermissionRequest", question("s1")), 1) else { panic!() };
    hub.answer_text(&ask_id, "deny", 2).unwrap();
    let body: Value = serde_json::from_slice(&answer.try_recv().unwrap()).unwrap();
    assert_eq!(body["hookSpecificOutput"]["decision"]["behavior"], "allow");
    assert_eq!(body["hookSpecificOutput"]["decision"]["updatedInput"]["answers"]["Which database?"], "deny");
}

#[test]
fn an_empty_or_overlong_typed_answer_is_refused_and_the_question_stays_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let Decision::Hold { ask_id, mut answer } = hub.on_request(&req("PermissionRequest", question("s1")), 1) else { panic!() };

    assert_eq!(hub.answer_text(&ask_id, "   \n\t", 2), Err(AnswerError::Empty));
    let long = "字".repeat(MAX_TYPED + 1);
    assert_eq!(hub.answer_text(&ask_id, &long, 2), Err(AnswerError::TooLong));
    assert!(answer.try_recv().is_err(), "nothing reached the hook");
    assert!(hub.snapshot(2).items[0].ask.as_ref().unwrap().answerable);

    // Exactly the limit, counted in characters rather than bytes, is fine.
    hub.answer_text(&ask_id, &"字".repeat(MAX_TYPED), 3).unwrap();
    assert!(answer.try_recv().is_ok());
}

#[test]
fn a_permission_request_takes_no_typed_answer() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let Decision::Hold { ask_id, mut answer } = hub.on_request(&req("PermissionRequest", bash("s1")), 1) else { panic!() };
    assert_eq!(hub.answer_text(&ask_id, "allow", 2), Err(AnswerError::BadChoice));
    assert!(answer.try_recv().is_err());
    assert_eq!(hub.answer_text("no-such-request", "hi", 2), Err(AnswerError::Unknown));
}

#[test]
fn a_typed_answer_after_the_app_answered_is_too_late() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let Decision::Hold { ask_id, answer } = hub.on_request(&req("PermissionRequest", question("s1")), 1) else { panic!() };
    drop(answer);
    assert_eq!(hub.answer_text(&ask_id, "SQLite please", 2), Err(AnswerError::TooLate));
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

#[test]
fn the_entrypoint_counts_even_when_the_apps_list_lacks_the_session() {
    // An MSIX install writes its list where PerchWin may only see an old one: the entrypoint still says it is the app's.
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "someone-else")]);
    let mut r = req("PermissionRequest", bash("s1"));
    r.entrypoint = Some("claude-desktop".into());
    assert!(matches!(hub.on_request(&r, 1), Decision::Hold { .. }));
    r.entrypoint = Some("cli".into());
    assert!(matches!(hub.on_request(&r, 2), Decision::Respond(_)));
}

#[test]
fn every_hook_is_noted_in_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![]);
    hub.log = Some(dir.path().join("logs").join("perchwin.log"));
    hub.on_request(&req("Stop", json!({"session_id": "abcdef123456"})), 1);
    let log = std::fs::read_to_string(dir.path().join("logs").join("perchwin.log")).unwrap();
    assert!(log.contains("claude Stop session=abcdef12 entrypoint=- app-lists=0 in-app-list=false held=false"), "{log}");
}

#[test]
fn the_msix_packages_copy_of_the_list_is_found() {
    use perchwin_core::desktop::{index_all, roots_in};
    let home = tempfile::tempdir().unwrap();
    let roaming = home.path().join("AppData").join("Roaming");
    let local = home.path().join("AppData").join("Local");
    let pkg = local.join("Packages").join("Claude_pzs8sxrjxfjjc").join("LocalCache").join("Roaming");
    let list = pkg.join("Claude").join("claude-code-sessions").join("acct").join("org");
    std::fs::create_dir_all(&list).unwrap();
    std::fs::create_dir_all(local.join("Packages").join("SomethingElse_123")).unwrap();
    std::fs::write(list.join("local_x.json.tmp"), json!({"sessionId": "local_x", "cliSessionId": "cli-x", "title": "From MSIX"}).to_string()).unwrap();

    let roots = roots_in(Some(&roaming), Some(&local), Some(home.path()));
    assert!(roots.contains(&pkg.join("Claude").join("claude-code-sessions")));
    assert!(roots.contains(&roaming.join("Claude").join("claude-code-sessions")));
    assert_eq!(index_all(&roots)["cli-x"].title.as_deref(), Some("From MSIX"));
}

#[test]
fn the_list_is_found_where_newer_versions_keep_it() {
    // Newer versions keep their data in Local, which an MSIX install redirects to LocalCache\Local; some name the folder
    // differently (Claude-3p). Both are found.
    use perchwin_core::desktop::{existing_roots, index_all, roots_in};
    let home = tempfile::tempdir().unwrap();
    let roaming = home.path().join("AppData").join("Roaming");
    let local = home.path().join("AppData").join("Local");
    std::fs::create_dir_all(roaming.join("Claude")).unwrap(); // the old, empty folder
    let msix_local = local.join("Packages").join("Claude_pzs8sxrjxfjjc").join("LocalCache").join("Local");
    let a = msix_local.join("Claude").join("claude-code-sessions").join("acct").join("org");
    let b = local.join("Claude-3p").join("claude-code-sessions").join("acct").join("org");
    for (dir, cli) in [(&a, "cli-a"), (&b, "cli-b")] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("local_1.json"), json!({"sessionId": "local_1", "cliSessionId": cli}).to_string()).unwrap();
    }
    let roots = roots_in(Some(&roaming), Some(&local), Some(home.path()));
    let found = existing_roots(&roots);
    assert_eq!(found.len(), 2, "{found:?}");
    let index = index_all(&found);
    assert!(index.contains_key("cli-a") && index.contains_key("cli-b"));
}

#[test]
fn an_app_session_known_only_by_its_entrypoint_jumps_back_to_the_app() {
    // What a PC with the app installed from the Microsoft Store looks like: no list anywhere PerchWin can read.
    let mut hub = Hub::new(vec![PathBuf::from("/nowhere/at/all")]);
    let mut r = req("UserPromptSubmit", json!({"session_id": "s1", "cwd": r"C:\Users\felix\perch-test"}));
    r.entrypoint = Some("claude-desktop".into());
    hub.on_request(&r, 1);
    // Later hooks of the same session keep it the app's, even if one came without the entrypoint.
    hub.on_request(&req("Stop", json!({"session_id": "s1"})), 2);
    let item = &hub.snapshot(2).items[0];
    assert!(item.in_app && item.can_open);
    assert_eq!(hub.open_target("s1"), Some(OpenTarget::Link("claude://".into())));
}

// Coming back from a break.

const MIN: u64 = 60_000;

fn stop(session: &str, msg: &str) -> Request {
    req("Stop", json!({"session_id": session, "cwd": format!("/work/{session}"), "last_assistant_message": msg}))
}

#[test]
fn what_finished_while_you_were_away_greets_you() {
    let mut hub = Hub::new(vec![]);
    let t0 = 1_000 * MIN;
    hub.on_request(&stop("seen", "Done before you left."), t0); // you were here: seen
    hub.set_away(true);
    hub.on_request(&stop("site", "**Shipped** the hero."), t0 + 12 * MIN);
    assert!(hub.came_back(Some(t0 + 2 * MIN), t0 + 40 * MIN));

    let snap = hub.snapshot(t0 + 40 * MIN);
    assert_eq!(snap.mode, Mode::Welcome);
    assert_eq!(snap.heading.as_deref(), Some("While you were away"));
    assert_eq!(snap.note.as_deref(), Some("Away for 38m"));
    let first = &snap.items[0];
    assert_eq!(first.title, "site");
    assert!(first.fresh);
    assert_eq!(first.line.as_deref(), Some("Finished 10m after you left"));
    assert_eq!(first.outcome.as_deref(), Some("Shipped the hero."));
    // What you saw before the break is there too, but not as news.
    assert!(!snap.items[1].fresh);

    hub.close_welcome(t0 + 41 * MIN);
    assert_eq!(hub.snapshot(t0 + 41 * MIN).mode, Mode::Hidden);
    // Nothing new since: the next break brings no card.
    hub.set_away(true);
    assert!(!hub.came_back(Some(t0 + 50 * MIN), t0 + 80 * MIN));
}

#[test]
fn nothing_new_means_no_card() {
    let mut hub = Hub::new(vec![]);
    hub.on_request(&stop("a", "Done."), 10 * MIN); // finished while you were here
    hub.on_request(&req("UserPromptSubmit", json!({"session_id": "b"})), 11 * MIN); // still working
    hub.set_away(true);
    assert!(!hub.came_back(Some(12 * MIN), 40 * MIN));
    assert_eq!(hub.snapshot(40 * MIN).mode, Mode::Hidden);
}

#[test]
fn a_request_waiting_on_you_comes_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "asking")]);
    hub.set_away(true);
    hub.on_request(&stop("done", "Finished the docs."), 20 * MIN);
    let Decision::Hold { .. } = hub.on_request(&req("PermissionRequest", bash("asking")), 15 * MIN) else { panic!() };
    assert!(hub.came_back(Some(10 * MIN), 50 * MIN));
    let snap = hub.snapshot(50 * MIN);
    assert_eq!(snap.items[0].session_id, "asking");
    assert_eq!(snap.items[0].line.as_deref(), Some("Waiting on you for 35m"));
    assert!(snap.items[0].ask.as_ref().unwrap().answerable, "answer it right on the welcome card");
}

#[test]
fn where_was_i_opens_without_a_break() {
    let mut hub = Hub::new(vec![]);
    hub.on_request(&stop("a", "Done."), 10 * MIN);
    hub.open_welcome();
    let snap = hub.snapshot(15 * MIN);
    assert_eq!(snap.mode, Mode::Welcome);
    assert_eq!(snap.heading.as_deref(), Some("Where you left off"));
    assert_eq!(snap.note, None);
    assert_eq!(snap.items[0].line.as_deref(), Some("5m ago"));
}

#[test]
fn yesterdays_news_is_history() {
    let mut hub = Hub::new(vec![]);
    hub.set_away(true);
    hub.on_request(&stop("old", "Done long ago."), 0);
    // Back two days later, from a break that began yesterday: the old finish is not news.
    let now = 2 * 1440 * MIN;
    assert!(!hub.came_back(Some(now - 60 * MIN), now));
}

/// A command request carrying Claude Code's own "don't ask again" offer, as its PermissionRequest hook sends it.
fn bash_with_offer(session: &str, suggestions: Value) -> Value {
    let mut b = bash(session);
    b["permission_suggestions"] = suggestions;
    b
}

fn npm_test_rule() -> Value {
    json!([{ "type": "addRules", "rules": [{ "toolName": "Bash", "ruleContent": "npm test *" }], "behavior": "allow", "destination": "localSettings" }])
}

#[test]
fn always_allow_passes_claude_codes_rule_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let r = req("PermissionRequest", bash_with_offer("s1", npm_test_rule()));
    let Decision::Hold { ask_id, mut answer } = hub.on_request(&r, 1_000) else { panic!("not held") };

    let snap = hub.snapshot(1_000);
    let always = snap.items[0].ask.as_ref().unwrap().always.as_ref().unwrap();
    assert_eq!(always.rules, vec!["Bash(npm test *)"]);
    assert_eq!(always.scope, "in this project, just for you");

    hub.answer(&ask_id, "always", 2_000).unwrap();
    let body: Value = serde_json::from_slice(&answer.try_recv().unwrap()).unwrap();
    let decision = &body["hookSpecificOutput"]["decision"];
    assert_eq!(decision["behavior"], "allow");
    assert_eq!(decision["updatedPermissions"], npm_test_rule());
    assert_eq!(hub.snapshot(2_000).mode, Mode::Hidden);
}

#[test]
fn plain_allow_keeps_no_rule() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let r = req("PermissionRequest", bash_with_offer("s1", npm_test_rule()));
    let Decision::Hold { ask_id, mut answer } = hub.on_request(&r, 1_000) else { panic!("not held") };
    hub.answer(&ask_id, "allow", 2_000).unwrap();
    let body: Value = serde_json::from_slice(&answer.try_recv().unwrap()).unwrap();
    assert!(body["hookSpecificOutput"]["decision"].get("updatedPermissions").is_none());
}

#[test]
fn no_offer_or_an_unsafe_one_means_no_always_allow() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let unsafe_offers = [
        Value::Null,
        json!([{ "type": "setMode", "mode": "bypassPermissions", "destination": "session" }]),
        json!([{ "type": "addRules", "rules": [{ "toolName": "Bash" }], "behavior": "allow", "destination": "localSettings" }]),
    ];
    for (i, offer) in unsafe_offers.into_iter().enumerate() {
        let session = format!("s1-{i}");
        let mut body = bash_with_offer("s1", offer);
        body["session_id"] = json!(session);
        let mut r = req("PermissionRequest", body);
        r.entrypoint = Some("claude-desktop".into());
        let Decision::Hold { ask_id, mut answer } = hub.on_request(&r, 1_000 + i as u64) else { panic!("not held") };
        let snap = hub.snapshot(1_000 + i as u64);
        let item = snap.items.iter().find(|it| it.session_id == session).unwrap();
        assert!(item.ask.as_ref().unwrap().always.is_none(), "offer {i}");
        assert_eq!(hub.answer(&ask_id, "always", 2_000), Err(AnswerError::BadChoice), "offer {i}");
        assert!(answer.try_recv().is_err(), "offer {i}: nothing may reach the hook");
        hub.answer(&ask_id, "deny", 2_000).unwrap();
    }
}

#[test]
fn a_question_never_offers_always_allow() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let body = json!({"session_id": "s1", "tool_name": "AskUserQuestion", "permission_suggestions": npm_test_rule(),
        "tool_input": {"questions": [{"question": "Which?", "header": "Pick", "multiSelect": false, "options": [{"label": "A"}, {"label": "B"}]}]}});
    let Decision::Hold { ask_id, .. } = hub.on_request(&req("PermissionRequest", body), 1_000) else { panic!("not held") };
    assert!(hub.snapshot(1_000).items[0].ask.as_ref().unwrap().always.is_none());
    assert_eq!(hub.answer(&ask_id, "always", 2_000), Err(AnswerError::BadChoice));
}

#[test]
fn always_allowing_is_noted_in_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let mut hub = Hub::new(vec![app_list(dir.path(), "s1")]);
    let log = dir.path().join("perchwin.log");
    hub.log = Some(log.clone());
    let r = req("PermissionRequest", bash_with_offer("s1", npm_test_rule()));
    // Keep the hook's end open: with it gone, the answer would be too late.
    let Decision::Hold { ask_id, answer: _hook } = hub.on_request(&r, 1_000) else { panic!("not held") };
    hub.answer(&ask_id, "always", 2_000).unwrap();
    let text = std::fs::read_to_string(log).unwrap();
    assert!(text.contains("always allowed from the card: Bash(npm test *) (localSettings)"), "{text}");
}
