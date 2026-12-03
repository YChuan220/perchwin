//! What an agent asks for, put in words for the card, and the hook reply that answers it.
//! Port of `Ask` in Perch's LiveStatus.swift.

use crate::agent::Agent;
use crate::always::Always;
use crate::recap::{clip, file_name};
use serde::Serialize;
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AskKind {
    Permission,
    Question,
    Plan,
}

/// One question, its choices by label, and what each choice means as the agent described it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Question {
    pub text: String,
    pub header: String,
    pub multi_select: bool,
    pub options: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub id: String,
    pub agent: String,
    pub tool: String,
    pub kind: AskKind,
    /// "Claude wants to run a command", "Claude asked you something".
    pub title: String,
    /// The command, the file, the host, or the question itself.
    pub subject: String,
    /// Every question the agent asked, in order. Empty unless this is a question.
    pub questions: Vec<Question>,
    /// PerchWin can answer this from the card.
    pub answerable: bool,
    /// It came from the PreToolUse hook, so the reply has that hook's shape.
    pub via_pre_tool_use: bool,
    /// The helper (subagent) that asks, when it is not the session itself.
    pub helper: Option<String>,
    /// The tool's input, so an answer can be sent back with it.
    pub input: Value,
    /// The "don't ask again" rule Claude Code offers for this request, when the card may pass it on.
    pub always: Option<Always>,
}

/// Tools that run a command. `PowerShell` is Claude Code's shell tool on Windows.
const SHELLS: [&str; 9] = ["Bash", "bash", "shell", "exec_command", "local_shell", "container.exec", "PowerShell", "powershell", "shell_command"];

pub(crate) fn is_shell(tool: &str) -> bool {
    SHELLS.contains(&tool)
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

impl Ask {
    pub fn new(id: &str, agent: &str, tool: &str, input: &Value) -> Ask {
        let who = Agent::of(agent).short;
        let input = if input.is_object() { input.clone() } else { Value::Object(Map::new()) };
        let (kind, title, subject, questions, answerable);
        match tool {
            "AskUserQuestion" => {
                let qs: Vec<Question> = input
                    .get("questions")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(question).collect())
                    .unwrap_or_default();
                kind = AskKind::Question;
                title = format!("{who} asked you something");
                subject = clip(qs.first().map(|q| q.text.as_str()).unwrap_or("A question for you"), 140);
                // Up to nine choices fit the number keys; a question with none can only be answered in the app.
                answerable = Agent::of(agent).answers_questions()
                    && !qs.is_empty()
                    && qs.iter().all(|q| (1..=9).contains(&q.options.len()));
                questions = qs;
            }
            "pi_prompt" => {
                kind = AskKind::Question;
                title = format!("{who} asked you something");
                subject = clip(str_of(&input, "question").filter(|s| !s.is_empty()).unwrap_or("A question in the terminal"), 140);
                questions = vec![];
                answerable = false;
            }
            "ExitPlanMode" => {
                kind = AskKind::Plan;
                title = format!("{who} has a plan for you");
                subject = first_line(str_of(&input, "plan")).unwrap_or_else(|| "Read it before it starts".into());
                questions = vec![];
                answerable = false;
            }
            _ => {
                let (verb, what) = describe(tool, &input);
                kind = AskKind::Permission;
                title = format!("{who} wants to {verb}");
                subject = what;
                questions = vec![];
                answerable = Agent::of(agent).answers_from_notch;
            }
        }
        Ask {
            id: id.into(),
            agent: agent.into(),
            tool: tool.into(),
            kind,
            title,
            subject,
            questions,
            answerable,
            via_pre_tool_use: false,
            helper: None,
            input,
            always: None,
        }
    }

    /// What a one-line row says: a command without the plumbing that only shapes its output for the agent.
    pub fn brief(&self) -> String {
        if self.kind == AskKind::Permission && is_shell(&self.tool) {
            plain_command(&self.subject)
        } else {
            self.subject.clone()
        }
    }

    /// The hook reply that answers a question: each question's text to the chosen label (several joined with commas).
    pub fn reply_answers(&self, answers: &[(String, String)]) -> Vec<u8> {
        let mut input = self.input.clone();
        let mut map = Map::new();
        for (q, a) in answers {
            map.insert(q.clone(), Value::String(a.clone()));
        }
        input["answers"] = Value::Object(map);
        let out = if self.via_pre_tool_use {
            json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "allow", "updatedInput": input } })
        } else {
            json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": { "behavior": "allow", "updatedInput": input } } })
        };
        serde_json::to_vec(&out).unwrap_or_default()
    }

    /// The hook reply that answers this request. `choice` is "allow", "always" (allow, and apply the rule Claude Code
    /// offered so it does not ask again), "deny", or, for a single question, an option label.
    pub fn reply(&self, choice: &str) -> Vec<u8> {
        if self.kind == AskKind::Question && choice != "deny" {
            if let Some(q) = self.questions.first() {
                return self.reply_answers(&[(q.text.clone(), choice.to_string())]);
            }
        }
        let decision = if choice == "always" && self.always.is_some() {
            json!({ "behavior": "allow", "updatedPermissions": self.always.as_ref().map(|a| a.updates.clone()) })
        } else if choice == "allow" || choice == "always" {
            json!({ "behavior": "allow" })
        } else {
            json!({ "behavior": "deny", "message": "The user said no from PerchWin." })
        };
        serde_json::to_vec(&json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } }))
            .unwrap_or_default()
    }
}

fn question(q: &Value) -> Question {
    let opts: Vec<&Value> = q
        .get("options")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|o| o.get("label").map(Value::is_string).unwrap_or(false)).collect())
        .unwrap_or_default();
    Question {
        text: str_of(q, "question").unwrap_or("A question for you").into(),
        header: str_of(q, "header").unwrap_or("").into(),
        multi_select: q.get("multiSelect").or_else(|| q.get("multiple")).and_then(Value::as_bool).unwrap_or(false),
        options: opts.iter().filter_map(|o| str_of(o, "label").map(String::from)).collect(),
        notes: opts.iter().map(|o| str_of(o, "description").unwrap_or("").to_string()).collect(),
    }
}

/// The plan's first real line, without its markdown heading marks.
fn first_line(text: Option<&str>) -> Option<String> {
    text?
        .lines()
        .map(|l| l.trim_matches(|c: char| "#*-> \t".contains(c)))
        .find(|l| !l.is_empty())
        .map(|l| clip(l, 120))
}

/// `npm run build 2>&1 | tail -n 30; echo "EXIT: ${PIPESTATUS[0]}"` reads as `npm run build`. Only what trails the
/// command goes; a command that is nothing but plumbing is left as it is.
pub fn plain_command(command: &str) -> String {
    let trailing = [
        r"\s*;\s*echo\b[^;|&]*$",
        r"\s*\|\s*(tail|head)(\s+-{0,2}[\w=]+)*\s*$",
        r"\s+2>&1\s*$",
        r"\s+2>\s*/dev/null\s*$",
    ]
    .map(|p| regex::Regex::new(p).unwrap());
    let mut c = command.trim().to_string();
    loop {
        let hit = trailing.iter().find_map(|r| r.find(&c)).filter(|m| m.start() > 0);
        match hit {
            Some(m) => c.truncate(m.start()),
            None => break,
        }
    }
    if c.is_empty() { command.to_string() } else { c }
}

/// A verb for the title and the thing it acts on, in plain words.
pub fn describe(tool: &str, input: &Value) -> (String, String) {
    let path = ["file_path", "filePath", "path", "notebook_path"].iter().find_map(|k| str_of(input, k));
    let file = || path.map(file_name).unwrap_or("a file").to_string();
    let command = || -> String {
        match input.get("command") {
            Some(Value::String(c)) => c.clone(),
            Some(Value::Array(parts)) => {
                let parts: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
                // Codex wraps commands as ["bash", "-lc", "..."]; the last part is what you would read.
                if parts.len() >= 3 && ["bash", "zsh", "sh"].contains(&file_name(parts[0])) {
                    parts[parts.len() - 1].to_string()
                } else {
                    parts.join(" ")
                }
            }
            _ => str_of(input, "cmd").unwrap_or("").to_string(),
        }
    };
    let path_s = || path.unwrap_or("").to_string();
    if is_shell(tool) {
        let c = command();
        let first = c.lines().next().unwrap_or("").to_string();
        let what = if first.is_empty() { str_of(input, "description").unwrap_or("a command").to_string() } else { first };
        return ("run a command".into(), clip(&what, 140));
    }
    match tool {
        "Edit" | "MultiEdit" | "edit" | "multiedit" | "NotebookEdit" => (format!("edit {}", file()), path_s()),
        "Write" | "write" => (format!("write {}", file()), path_s()),
        "apply_patch" | "patch" => ("change files".into(), clip(str_of(input, "description").unwrap_or(""), 140)),
        "read" => (format!("read {}", file()), path_s()),
        "external_directory" => ("work outside the project".into(), path_s()),
        "WebFetch" | "webfetch" => {
            let url = str_of(input, "url").unwrap_or("");
            (format!("open {}", host(url).unwrap_or("a page")), url.to_string())
        }
        "WebSearch" | "websearch" => (
            "search the web".into(),
            format!("\u{201c}{}\u{201d}", clip(str_of(input, "query").unwrap_or(""), 100)),
        ),
        _ if tool.starts_with("mcp__") => {
            let parts: Vec<&str> = tool.split('_').filter(|p| !p.is_empty()).collect();
            let name = parts.last().copied().unwrap_or(tool);
            let server = if parts.len() > 2 { parts[1] } else { "" };
            (format!("use {name}"), if server.is_empty() { String::new() } else { format!("From {server}") })
        }
        _ => (format!("use {tool}"), clip(str_of(input, "description").unwrap_or(""), 140)),
    }
}

/// The host of a URL, without pulling in a URL parser for one line on a card.
fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let h = authority.rsplit('@').next()?.split(':').next()?;
    (!h.is_empty()).then_some(h)
}
