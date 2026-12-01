//! Ported from Perch's Tests/PerchCoreTests/LiveStatusTests.swift (the parts that do not need transcripts).

use perchwin_core::ask::{describe, plain_command, Ask, AskKind};
use perchwin_core::event::{HookEvent, Kind};
use perchwin_core::live::{Kind as Live, LiveStatus};
use serde_json::{json, Value};

fn event_as(name: &str, body: &str, agent: &str, id: &str) -> Option<HookEvent> {
    HookEvent::parse(agent, name, body.as_bytes(), id, 0, None)
}
fn event(name: &str, body: &str) -> Option<HookEvent> {
    event_as(name, body, "claude", "r1")
}
fn ask_of(e: Option<HookEvent>) -> Ask {
    match e.map(|e| e.kind) {
        Some(Kind::Asks(a)) => a,
        other => panic!("not an ask: {other:?}"),
    }
}
fn decision(reply: &[u8]) -> Value {
    let v: Value = serde_json::from_slice(reply).unwrap();
    v["hookSpecificOutput"]["decision"].clone()
}

#[test]
fn reads_the_events_perch_uses() {
    assert_eq!(event("UserPromptSubmit", r#"{"session_id":"s","prompt":"go"}"#).unwrap().kind, Kind::Started);
    assert_eq!(
        event("Stop", r#"{"session_id":"s","last_assistant_message":"Fixed it."}"#).unwrap().kind,
        Kind::Finished { message: Some("Fixed it.".into()) }
    );
    assert_eq!(event("StopFailure", r#"{"session_id":"s"}"#).unwrap().kind, Kind::Failed);
    assert_eq!(event_as("Interrupt", r#"{"session_id":"s"}"#, "codex", "r1").unwrap().kind, Kind::Interrupted);
    assert!(event("Notification", r#"{"session_id":"s"}"#).is_none());
    assert!(event("Stop", r#"{"last_assistant_message":"no session"}"#).is_none());
    assert!(event("Stop", "not json").is_none());
}

#[test]
fn reads_cursors_hooks_by_their_chat_id() {
    let c = |n: &str, b: &str| event_as(n, b, "cursor", "r1");
    assert_eq!(c("beforeSubmitPrompt", r#"{"conversation_id":"c1","prompt":"go"}"#).unwrap().kind, Kind::Started);
    assert_eq!(c("postToolUse", r#"{"conversation_id":"c1","tool_name":"Shell"}"#).unwrap().kind, Kind::ToolRan { tool: "Shell".into() });
    assert_eq!(c("stop", r#"{"conversation_id":"c1","status":"completed"}"#).unwrap().kind, Kind::Finished { message: None });
    assert_eq!(c("stop", r#"{"conversation_id":"c1","status":"aborted"}"#).unwrap().kind, Kind::Interrupted);
    assert_eq!(c("stop", r#"{"conversation_id":"c1","status":"error"}"#).unwrap().kind, Kind::Failed);
    assert!(c("afterAgentThought", r#"{"conversation_id":"c1"}"#).is_none());
    assert!(c("stop", r#"{"status":"completed"}"#).is_none());
}

#[test]
fn a_command_reads_as_what_it_runs() {
    let a = ask_of(event(
        "PermissionRequest",
        r#"{"session_id":"s","tool_name":"Bash","tool_input":{"command":"npm run build\nnpm test","description":"Build"}}"#,
    ));
    assert_eq!(a.title, "Claude wants to run a command");
    assert_eq!(a.subject, "npm run build");
    assert_eq!(a.kind, AskKind::Permission);
    assert!(a.answerable);
}

#[test]
fn a_powershell_command_reads_the_same_way() {
    let a = ask_of(event("PermissionRequest", r#"{"session_id":"s","tool_name":"PowerShell","tool_input":{"command":"Get-ChildItem -Recurse"}}"#));
    assert_eq!(a.title, "Claude wants to run a command");
    assert_eq!(a.subject, "Get-ChildItem -Recurse");
}

#[test]
fn codex_commands_are_unwrapped_but_answered_in_the_app() {
    let a = ask_of(event_as("PermissionRequest", r#"{"session_id":"s","tool_name":"shell","tool_input":{"command":["bash","-lc","rm -rf build"]}}"#, "codex", "r1"));
    assert_eq!(a.title, "Codex wants to run a command");
    assert_eq!(a.subject, "rm -rf build");
    assert!(!a.answerable);
}

#[test]
fn the_row_says_the_command_without_its_output_plumbing() {
    assert_eq!(plain_command("npm run build 2>&1 | tail -20"), "npm run build");
    assert_eq!(plain_command(r#"npm run build 2>&1 | tail -n 30; echo "EXIT: ${PIPESTATUS[0]}""#), "npm run build");
    assert_eq!(plain_command("swift test 2>/dev/null | head -n 40"), "swift test");
    assert_eq!(plain_command("git log | grep fix"), "git log | grep fix");
    assert_eq!(plain_command("echo hi"), "echo hi");
    let a = Ask::new("r", "claude", "Bash", &json!({"command": "npm run build 2>&1 | tail -20"}));
    assert_eq!(a.subject, "npm run build 2>&1 | tail -20");
    assert_eq!(a.brief(), "npm run build");
    assert_eq!(Ask::new("r", "claude", "Edit", &json!({"file_path": "/a/x 2>&1"})).brief(), "/a/x 2>&1");
}

#[test]
fn edits_web_and_tools_read_plainly() {
    assert_eq!(describe("Edit", &json!({"file_path": "/a/b/Settings.swift"})).0, "edit Settings.swift");
    assert_eq!(describe("Edit", &json!({"file_path": r"C:\Users\felix\site\index.html"})).0, "edit index.html");
    assert_eq!(describe("WebFetch", &json!({"url": "https://docs.swift.org/x"})).0, "open docs.swift.org");
    assert_eq!(describe("mcp__linear__save_issue", &json!({})), ("use issue".into(), "From linear".into()));
}

#[test]
fn an_opencode_request_outlives_a_tool_run_beside_it() {
    let ask = event_as("PermissionRequest", r#"{"session_id":"s","tool_name":"bash","tool_input":{"command":"npm run build"}}"#, "opencode", "r1").unwrap();
    let mut s = LiveStatus::apply(&ask, None);
    s = LiveStatus::apply(&event_as("PostToolUse", r#"{"session_id":"s","tool_name":"codegraph"}"#, "opencode", "x").unwrap(), Some(s));
    assert_eq!(s.kind, Live::Asking);
    assert_eq!(s.asks.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["r1"]);
    s.settle("r1", 1);
    assert_eq!(s.kind, Live::Working);
    assert!(s.asks.is_empty());
    let claude = LiveStatus::apply(
        &event("PostToolUse", r#"{"session_id":"s","tool_name":"Bash"}"#).unwrap(),
        Some(LiveStatus::apply(&event("PermissionRequest", r#"{"session_id":"s","tool_name":"Bash","tool_input":{"command":"ls"}}"#).unwrap(), None)),
    );
    assert_eq!(claude.kind, Live::Working);
    assert!(claude.asks.is_empty());
}

#[test]
fn a_single_question_can_be_answered_from_the_card() {
    let body = r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Which database?","header":"DB","multiSelect":false,"options":[{"label":"Postgres","description":""},{"label":"SQLite","description":""}]}]}}"#;
    let a = ask_of(event("PermissionRequest", body));
    assert_eq!(a.kind, AskKind::Question);
    assert_eq!(a.questions[0].options, ["Postgres", "SQLite"]);
    assert!(a.answerable);
    let d = decision(&a.reply("SQLite"));
    assert_eq!(d["behavior"], "allow");
    assert_eq!(d["updatedInput"]["answers"], json!({"Which database?": "SQLite"}));
    assert_eq!(d["updatedInput"]["questions"].as_array().unwrap().len(), 1);
}

#[test]
fn several_questions_are_answered_together() {
    let body = r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Backdrop?","header":"Backdrop","options":[{"label":"Studio","description":"Light"},{"label":"Yard"}]},{"question":"Lights?","multiSelect":true,"options":[{"label":"Key"},{"label":"Rim"},{"label":"Fill"}]}]}}"#;
    let a = ask_of(event("PermissionRequest", body));
    assert!(a.answerable);
    assert_eq!(a.questions.len(), 2);
    assert_eq!(a.questions[0].header, "Backdrop");
    assert_eq!(a.questions[0].notes, ["Light", ""]);
    assert!(a.questions[1].multi_select);
    let d = decision(&a.reply_answers(&[("Backdrop?".into(), "Yard".into()), ("Lights?".into(), "Key, Rim".into())]));
    assert_eq!(d["updatedInput"]["answers"], json!({"Backdrop?": "Yard", "Lights?": "Key, Rim"}));
}

#[test]
fn a_question_without_choices_is_answered_in_the_app() {
    let a = ask_of(event("PermissionRequest", r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Name it?","options":[]}]}}"#));
    assert!(!a.answerable);
}

#[test]
fn allow_and_deny_are_hook_decisions() {
    let a = Ask::new("1", "claude", "Bash", &json!({"command": "ls"}));
    assert_eq!(decision(&a.reply("allow"))["behavior"], "allow");
    let d = decision(&a.reply("deny"));
    assert_eq!(d["behavior"], "deny");
    assert!(d["message"].is_string());
}

#[test]
fn status_follows_the_turn() {
    let ask = Ask::new("r1", "claude", "Bash", &json!({"command": "ls"}));
    let e = |k: Kind| HookEvent::new("claude", "s", k, 0);
    let mut s = LiveStatus::apply(&e(Kind::Started), None);
    assert_eq!(s.kind, Live::Working);
    s = LiveStatus::apply(&e(Kind::Asks(ask.clone())), Some(s));
    assert_eq!(s.kind, Live::Asking);
    assert_eq!(s.asks.len(), 1);
    s = LiveStatus::apply(&e(Kind::ToolRan { tool: "Bash".into() }), Some(s));
    assert_eq!(s.kind, Live::Working);
    assert!(s.asks.is_empty());
    s = LiveStatus::apply(&e(Kind::Asks(ask)), Some(s));
    s.settle("r1", 0);
    assert_eq!(s.kind, Live::Working);
    s = LiveStatus::apply(&e(Kind::Finished { message: Some("Done.".into()) }), Some(s));
    assert_eq!(s.kind, Live::Finished);
}

#[test]
fn a_helper_at_work_does_not_answer_the_sessions_question() {
    assert_eq!(event("PostToolUse", r#"{"session_id":"s","tool_name":"Bash","agent_id":"a1"}"#).unwrap().helper.as_deref(), Some("a1"));
    assert_eq!(event("PostToolUse", r#"{"session_id":"s","tool_name":"Bash"}"#).unwrap().helper, None);
    let own = ask_of(event_as("PermissionRequest", r#"{"session_id":"s","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Ship it?","options":[{"label":"Yes"},{"label":"No"}]}]}}"#, "claude", "q"));
    let helpers = ask_of(event_as("PermissionRequest", r#"{"session_id":"s","agent_id":"a1","tool_name":"Bash","tool_input":{"command":"rm -rf dist"}}"#, "claude", "h"));
    assert_eq!(own.helper, None);
    assert_eq!(helpers.helper.as_deref(), Some("a1"));
    let ran = |helper: Option<&str>, at: u64| {
        let mut e = HookEvent::new("claude", "s", Kind::ToolRan { tool: "Bash".into() }, at);
        e.helper = helper.map(String::from);
        e
    };
    let ids = |s: &LiveStatus| s.asks.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
    let mut s = LiveStatus::apply(&HookEvent::new("claude", "s", Kind::Asks(own), 0), None);
    s = LiveStatus::apply(&HookEvent::new("claude", "s", Kind::Asks(helpers), 0), Some(s));
    s = LiveStatus::apply(&ran(Some("a2"), 5), Some(s));
    assert_eq!(s.kind, Live::Asking);
    assert_eq!(ids(&s), ["q", "h"]);
    assert_eq!(s.at, 0);
    s = LiveStatus::apply(&ran(Some("a1"), 6), Some(s));
    assert_eq!(s.kind, Live::Asking);
    assert_eq!(ids(&s), ["q"]);
    s = LiveStatus::apply(&ran(None, 7), Some(s));
    assert_eq!(s.kind, Live::Working);
    assert!(s.asks.is_empty());
    s = LiveStatus::apply(&HookEvent::new("claude", "s", Kind::Finished { message: None }, 8), Some(s));
    s = LiveStatus::apply(&ran(Some("a1"), 9), Some(s));
    assert_eq!(s.kind, Live::Working);
}

#[test]
fn a_hook_says_which_process_sent_it() {
    assert_eq!(HookEvent::parse("pi", "UserPromptSubmit", br#"{"session_id":"019f","pid":4242}"#, "r", 0, None).unwrap().pid, Some(4242));
    assert_eq!(HookEvent::parse("claude", "Stop", br#"{"session_id":"s"}"#, "r", 0, Some(77)).unwrap().pid, Some(77));
    assert_eq!(HookEvent::parse("claude", "Stop", br#"{"session_id":"s"}"#, "r", 0, None).unwrap().pid, None);
}

#[test]
fn a_question_from_the_pre_tool_use_hook_is_answered_in_that_hooks_shape() {
    let a = ask_of(event_as("PreToolUse", r#"{"session_id":"s3","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Colour?","options":[{"label":"Red"},{"label":"Blue"}]}]}}"#, "claude", "p1"));
    assert!(a.answerable);
    assert!(a.via_pre_tool_use);
    let out: Value = serde_json::from_slice(&a.reply("Red")).unwrap();
    let h = &out["hookSpecificOutput"];
    assert_eq!(h["hookEventName"], "PreToolUse");
    assert_eq!(h["permissionDecision"], "allow");
    assert_eq!(h["updatedInput"]["answers"], json!({"Colour?": "Red"}));
}

#[test]
fn pre_tool_use_for_anything_else_is_ignored() {
    assert!(event_as("PreToolUse", r#"{"session_id":"s","tool_name":"Bash","tool_input":{"command":"ls"}}"#, "claude", "p2").is_none());
}

#[test]
fn a_pi_prompt_is_shown_and_answered_in_the_terminal() {
    let a = ask_of(event_as("PermissionRequest", r#"{"session_id":"019f","tool_name":"pi_prompt","tool_input":{"question":"Overwrite failed.txt?"}}"#, "pi", "r"));
    assert_eq!(a.kind, AskKind::Question);
    assert_eq!(a.title, "pi asked you something");
    assert_eq!(a.subject, "Overwrite failed.txt?");
    assert!(!a.answerable);
}
