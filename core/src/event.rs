//! Something an agent told PerchWin through a hook, the moment it happened. Port of `HookEvent` in Perch's LiveStatus.swift.

use crate::always::Always;
use crate::ask::{Ask, AskKind};
use crate::Millis;
use serde_json::Value;

// One event at a time passes through: the size of `Asks` costs nothing worth boxing for.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// You sent a prompt: the agent is working.
    Started,
    /// A tool ran, so the agent is working (and any question about it has been answered).
    ToolRan { tool: String },
    /// The agent asks before going on: permission for a tool, a question, or a plan.
    Asks(Ask),
    /// The turn is over. `message` is the agent's last reply.
    Finished { message: Option<String> },
    /// The turn ended on an error (rate limit, server error).
    Failed,
    /// You stopped it.
    Interrupted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HookEvent {
    pub agent: String,
    pub session_id: String,
    pub kind: Kind,
    pub at: Millis,
    /// The process that sent it, or the hook's parent.
    pub pid: Option<u32>,
    /// The helper (subagent) it came from: Claude sends the session's own id with a helper's hooks, and `agent_id` beside it.
    pub helper: Option<String>,
    /// Where the session runs, when the hook says (Claude Code sends `cwd`).
    pub cwd: Option<String>,
}

impl HookEvent {
    pub fn new(agent: &str, session_id: &str, kind: Kind, at: Millis) -> HookEvent {
        HookEvent { agent: agent.into(), session_id: session_id.into(), kind, at, pid: None, helper: None, cwd: None }
    }

    /// Reads a hook's JSON body. `event` is the hook event name. `None` for anything PerchWin does not use.
    pub fn parse(agent: &str, event: &str, body: &[u8], request_id: &str, at: Millis, pid: Option<u32>) -> Option<HookEvent> {
        let o: Value = serde_json::from_slice(body).ok()?;
        if !o.is_object() {
            return None;
        }
        if agent == "cursor" {
            return cursor(event, &o, at);
        }
        let s = |k: &str| o.get(k).and_then(Value::as_str);
        let session = s("session_id").filter(|v| !v.is_empty())?;
        let helper = s("agent_id").filter(|v| !v.is_empty()).map(String::from);
        let input = o.get("tool_input").cloned().unwrap_or(Value::Null);
        let kind = match event {
            "UserPromptSubmit" => Kind::Started,
            "PostToolUse" => Kind::ToolRan { tool: s("tool_name").unwrap_or("").into() },
            "PermissionRequest" => {
                let mut a = Ask::new(request_id, agent, s("tool_name").unwrap_or("tool"), &input);
                a.helper = helper.clone();
                if a.kind == AskKind::Permission {
                    a.always = Always::from_suggestions(o.get("permission_suggestions"));
                }
                Kind::Asks(a)
            }
            "PreToolUse" => {
                // Only for a question: Bypass permissions mode sends no PermissionRequest for it, but this hook still runs.
                if agent != "claude" || s("tool_name") != Some("AskUserQuestion") {
                    return None;
                }
                let mut a = Ask::new(request_id, agent, "AskUserQuestion", &input);
                a.via_pre_tool_use = true;
                a.helper = helper.clone();
                Kind::Asks(a)
            }
            "Stop" => Kind::Finished { message: s("last_assistant_message").map(String::from) },
            "StopFailure" => Kind::Failed,
            "Interrupt" => Kind::Interrupted,
            _ => return None,
        };
        let mut e = HookEvent::new(agent, session, kind, at);
        e.pid = pid.or_else(|| o.get("pid").and_then(Value::as_u64).map(|p| p as u32));
        e.helper = helper;
        e.cwd = s("cwd").filter(|v| !v.is_empty()).map(String::from);
        Some(e)
    }
}

/// Cursor's hooks name their events in camelCase and carry the chat's id as `conversation_id`.
fn cursor(event: &str, o: &Value, at: Millis) -> Option<HookEvent> {
    let s = |k: &str| o.get(k).and_then(Value::as_str);
    let session = s("conversation_id").or_else(|| s("session_id")).filter(|v| !v.is_empty())?;
    let kind = match event {
        "beforeSubmitPrompt" => Kind::Started,
        "postToolUse" | "postToolUseFailure" => Kind::ToolRan { tool: s("tool_name").unwrap_or("").into() },
        "stop" => match s("status") {
            Some("aborted") => Kind::Interrupted,
            Some("error") => Kind::Failed,
            _ => Kind::Finished { message: None },
        },
        _ => return None,
    };
    Some(HookEvent::new("cursor", session, kind, at))
}
