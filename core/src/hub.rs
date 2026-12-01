//! The one place that decides: what each session is doing, which requests are held for you, and what the card shows.
//! The page only draws the snapshot it gets and reports what you chose, as in Perch.

use crate::agent::Agent;
use crate::ask::{Ask, AskKind};
use crate::desktop::{self, Entry};
use crate::event::{HookEvent, Kind as EventKind};
use crate::live::{Kind as LiveKind, LiveStatus};
use crate::recap;
use crate::wire::Request;
use crate::Millis;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use tokio::sync::oneshot;

/// How long a finished or failed session stays on the card by itself.
pub const ALERT_MS: Millis = 9_000;
/// The most sessions kept in memory.
const MAX_SESSIONS: usize = 50;

#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub agent: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
    /// The Claude app's id for it, when the app runs it.
    pub desktop_id: Option<String>,
    pub live: LiveStatus,
    pub pid: Option<u32>,
}

/// What to do with a hook's connection.
pub enum Decision {
    /// Answer now. Empty: no decision, the agent's own prompt decides.
    Respond(Vec<u8>),
    /// Keep the hook waiting until you answer on the card, or it goes away.
    Hold { ask_id: String, answer: oneshot::Receiver<Vec<u8>> },
}

#[derive(Debug, PartialEq, Eq)]
pub enum AnswerError {
    /// No such request is open.
    Unknown,
    /// Not a choice this request takes.
    BadChoice,
    /// The hook is gone: answered in the app, or the session ended.
    TooLate,
}

/// Where Jump back goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTarget {
    /// A `claude://` link into the Claude app.
    Link(String),
    /// A folder, for a session that runs in a terminal (opened in VS Code).
    Folder(String),
}

pub struct Hub {
    sessions: HashMap<String, Session>,
    held: HashMap<String, oneshot::Sender<Vec<u8>>>,
    /// Sessions shown by themselves until a time: they finished or failed while you were elsewhere.
    alerts: HashMap<String, Millis>,
    /// The list of every session is open (the shortcut or the tray).
    pub list_open: bool,
    desktop_roots: Vec<PathBuf>,
    next_id: u64,
    /// A file every hook is noted in, so a problem on someone's PC can be read rather than guessed.
    pub log: Option<PathBuf>,
}

/// The first 8 characters of an id: enough to tell sessions apart in the log.
fn short(id: &str) -> String {
    id.chars().take(8).collect()
}

impl Hub {
    pub fn new(desktop_roots: Vec<PathBuf>) -> Hub {
        Hub { sessions: HashMap::new(), held: HashMap::new(), alerts: HashMap::new(), list_open: false, desktop_roots, next_id: 0, log: None }
    }

    /// Adds a line to the log, starting it over once it passes 512 KB.
    pub fn note(&self, line: &str) {
        use std::io::Write;
        let Some(path) = &self.log else { return };
        if std::fs::metadata(path).map(|m| m.len() > 512 * 1024).unwrap_or(false) {
            let _ = std::fs::rename(path, path.with_extension("old.log"));
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{} {}", crate::now_ms(), line);
        }
    }

    pub fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.sessions.values()
    }

    /// What the Claude app knows of a session, and how many of its lists could be read.
    fn desktop_entry(&self, session_id: &str) -> (usize, Option<Entry>) {
        let roots = desktop::existing_roots(&self.desktop_roots);
        (roots.len(), desktop::index_all(&roots).remove(session_id))
    }

    /// Where PerchWin looks for the Claude app's sessions, and which of those places exist. For the log.
    pub fn describe_roots(&self) -> String {
        self.desktop_roots
            .iter()
            .map(|r| format!("{} {}", if r.is_dir() { "[found]  " } else { "[missing]" }, r.display()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Whether the card can answer this request with what it can draw today: allow or deny, or one question with
    /// one choice to pick.
    fn card_answers(a: &Ask) -> bool {
        a.answerable
            && match a.kind {
                AskKind::Permission => true,
                AskKind::Question => a.questions.len() == 1 && !a.questions[0].multi_select,
                AskKind::Plan => false,
            }
    }

    /// A hook arrived. Updates the session and says what to do with the connection.
    pub fn on_request(&mut self, req: &Request, now: Millis) -> Decision {
        if !Agent::known(&req.agent) {
            return Decision::Respond(vec![]);
        }
        self.next_id += 1;
        let request_id = format!("r{}-{}", now, self.next_id);
        let Some(mut event) = HookEvent::parse(&req.agent, &req.event, req.body.as_bytes(), &request_id, now, req.pid) else {
            return Decision::Respond(vec![]);
        };
        let (lists, entry) = self.desktop_entry(&event.session_id);

        // Only the Claude app runs this hook alongside its own prompt. Anywhere else (a terminal, `claude -p`) the prompt
        // waits for the hook, so holding it would freeze the session: those are answered at once, with no decision.
        // The app's list says which sessions are its own; the entrypoint Claude Code runs with says so too, and covers a
        // list PerchWin cannot see (an MSIX install keeps it out of sight) or has not been written yet.
        let by_entrypoint = req.entrypoint.as_deref() == Some("claude-desktop");
        let in_app = entry.is_some() || by_entrypoint;

        let mut decision = Decision::Respond(vec![]);
        if let EventKind::Asks(ask) = &mut event.kind {
            if Self::card_answers(ask) && in_app && !ask.via_pre_tool_use {
                let (tx, rx) = oneshot::channel();
                self.held.insert(ask.id.clone(), tx);
                decision = Decision::Hold { ask_id: ask.id.clone(), answer: rx };
            } else {
                // Shown on the card, answered where it is asked.
                ask.answerable = false;
            }
        }

        self.note(&format!(
            "{} {} session={} entrypoint={} app-lists={} in-app-list={} held={}",
            req.agent,
            req.event,
            short(&event.session_id),
            req.entrypoint.as_deref().unwrap_or("-"),
            lists,
            entry.is_some(),
            matches!(decision, Decision::Hold { .. }),
        ));

        let prev = self.sessions.remove(&event.session_id);
        let live = LiveStatus::apply(&event, prev.as_ref().map(|s| s.live.clone()));
        let session = Session {
            id: event.session_id.clone(),
            agent: event.agent.clone(),
            title: entry.as_ref().and_then(|e| e.title.clone()).or_else(|| prev.as_ref().and_then(|s| s.title.clone())),
            cwd: event.cwd.clone().or_else(|| entry.as_ref().and_then(|e| e.cwd.clone())).or_else(|| prev.as_ref().and_then(|s| s.cwd.clone())),
            desktop_id: entry.map(|e| e.id).or_else(|| prev.as_ref().and_then(|s| s.desktop_id.clone())),
            pid: event.pid.or_else(|| prev.as_ref().and_then(|s| s.pid)),
            live,
        };
        match session.live.kind {
            LiveKind::Finished | LiveKind::Failed => {
                self.alerts.insert(session.id.clone(), now + ALERT_MS);
            }
            _ => {
                self.alerts.remove(&session.id);
            }
        }
        self.sessions.insert(session.id.clone(), session);
        self.trim();
        // Requests the turn moved past are let go: their hook gets no decision.
        let open: std::collections::HashSet<&str> =
            self.sessions.values().flat_map(|s| s.live.asks.iter().map(|a| a.id.as_str())).collect();
        self.held.retain(|id, _| open.contains(id.as_str()));
        decision
    }

    fn trim(&mut self) {
        if self.sessions.len() <= MAX_SESSIONS {
            return;
        }
        let mut by_age: Vec<(Millis, String)> = self.sessions.values().map(|s| (s.live.at, s.id.clone())).collect();
        by_age.sort();
        for (_, id) in by_age.into_iter().take(self.sessions.len() - MAX_SESSIONS) {
            if self.sessions.get(&id).map(|s| s.live.kind != LiveKind::Asking).unwrap_or(true) {
                self.sessions.remove(&id);
                self.alerts.remove(&id);
            }
        }
    }

    fn find_ask(&self, ask_id: &str) -> Option<(&Session, &Ask)> {
        self.sessions.values().find_map(|s| s.live.asks.iter().find(|a| a.id == ask_id).map(|a| (s, a)))
    }

    /// You chose on the card. `choice` is "allow", "deny", or a question's option label.
    pub fn answer(&mut self, ask_id: &str, choice: &str, now: Millis) -> Result<(), AnswerError> {
        let (session_id, body) = {
            let (s, a) = self.find_ask(ask_id).ok_or(AnswerError::Unknown)?;
            let ok = match a.kind {
                AskKind::Question => choice == "deny" || a.questions.first().map(|q| q.options.iter().any(|o| o == choice)).unwrap_or(false),
                _ => choice == "allow" || choice == "deny",
            };
            if !ok {
                return Err(AnswerError::BadChoice);
            }
            (s.id.clone(), a.reply(choice))
        };
        let sent = self.held.remove(ask_id).map(|tx| tx.send(body).is_ok()).unwrap_or(false);
        if let Some(s) = self.sessions.get_mut(&session_id) {
            s.live.settle(ask_id, now);
        }
        if sent { Ok(()) } else { Err(AnswerError::TooLate) }
    }

    /// A held request's hook went away: answered in the app, or the session ended.
    pub fn abandon(&mut self, ask_id: &str, now: Millis) {
        self.held.remove(ask_id);
        for s in self.sessions.values_mut() {
            s.live.settle(ask_id, now);
        }
    }

    pub fn dismiss(&mut self, session_id: &str) {
        self.alerts.remove(session_id);
    }

    /// Drops alerts whose time is up. True when the card changes.
    pub fn expire(&mut self, now: Millis) -> bool {
        let before = self.alerts.len();
        self.alerts.retain(|_, until| *until > now);
        before != self.alerts.len()
    }

    pub fn open_target(&self, session_id: &str) -> Option<OpenTarget> {
        let s = self.sessions.get(session_id)?;
        if let Some(id) = &s.desktop_id {
            return Some(OpenTarget::Link(desktop::open_link(id)));
        }
        s.cwd.clone().map(OpenTarget::Folder)
    }

    pub fn snapshot(&self, now: Millis) -> Snapshot {
        let shown = |s: &Session| s.live.kind == LiveKind::Asking || self.alerts.get(&s.id).map(|u| *u > now).unwrap_or(false);
        let mut items: Vec<&Session> = if self.list_open {
            self.sessions.values().collect()
        } else {
            self.sessions.values().filter(|s| shown(s)).collect()
        };
        // What needs you first, then the newest.
        items.sort_by(|a, b| {
            (b.live.kind == LiveKind::Asking).cmp(&(a.live.kind == LiveKind::Asking)).then(b.live.at.cmp(&a.live.at))
        });
        items.truncate(12);
        let mode = if self.list_open {
            Mode::List
        } else if items.is_empty() {
            Mode::Hidden
        } else {
            Mode::Alert
        };
        Snapshot { mode, items: items.into_iter().map(|s| self.item(s)).collect() }
    }

    fn item(&self, s: &Session) -> Item {
        let agent = Agent::of(&s.agent);
        let ask = s.live.asks.last();
        let text = match s.live.kind {
            LiveKind::Working => format!("{} is working", agent.name),
            LiveKind::Asking => ask.map(|a| a.title.clone()).unwrap_or_else(|| format!("{} needs you", agent.short)),
            LiveKind::Finished => format!("{} finished", agent.short),
            LiveKind::Stopped => format!("You stopped {}", agent.short),
            LiveKind::Failed => format!("{} stopped on an error", agent.short),
        };
        let folder = s.cwd.as_deref().map(|c| recap::file_name(c).to_string());
        Item {
            session_id: s.id.clone(),
            title: s.title.clone().or_else(|| folder.clone()).unwrap_or_else(|| format!("{} session", agent.short)),
            folder,
            status: s.live.kind,
            text,
            outcome: if s.live.kind == LiveKind::Finished { recap::outcome(s.live.outcome.as_deref()) } else { None },
            at: s.live.at,
            in_app: s.desktop_id.is_some(),
            can_open: s.desktop_id.is_some() || s.cwd.is_some(),
            ask: ask.map(|a| AskView {
                id: a.id.clone(),
                kind: a.kind,
                title: a.title.clone(),
                subject: a.subject.clone(),
                answerable: a.answerable && self.held.contains_key(&a.id),
                options: if a.kind == AskKind::Question { a.questions.first().map(|q| q.options.clone()).unwrap_or_default() } else { vec![] },
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Nothing to show: the window hides.
    Hidden,
    /// Something needs you or just finished.
    Alert,
    /// You opened the list.
    List,
}

/// What the page draws. It never decides anything.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub mode: Mode,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub session_id: String,
    pub title: String,
    pub folder: Option<String>,
    pub status: LiveKind,
    pub text: String,
    pub outcome: Option<String>,
    pub at: Millis,
    pub in_app: bool,
    pub can_open: bool,
    pub ask: Option<AskView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AskView {
    pub id: String,
    pub kind: AskKind,
    pub title: String,
    pub subject: String,
    /// The card shows Allow and Deny (or the choices) only when this is true.
    pub answerable: bool,
    pub options: Vec<String>,
}
