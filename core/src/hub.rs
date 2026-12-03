//! The one place that decides: what each session is doing, which requests are held for you, and what the card shows.
//! The page only draws the snapshot it gets and reports what you chose, as in Perch.

use crate::agent::Agent;
use crate::always::{Always, AlwaysView};
use crate::away;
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
/// The longest answer you can type on the card, in characters. The card's text box stops there too.
pub const MAX_TYPED: usize = 2_000;
/// The most sessions kept in memory.
const MAX_SESSIONS: usize = 50;

#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub agent: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
    /// The Claude app's id for it, when its list could be read.
    pub desktop_id: Option<String>,
    /// The Claude app runs it: its list says so, or Claude Code said it was started by the app.
    pub in_app: bool,
    pub live: LiveStatus,
    pub pid: Option<u32>,
    /// When you last saw it: answered it, opened it, put its card away, or it spoke up while you were at the PC.
    pub seen_at: Millis,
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
    /// Not a choice this request takes (or a typed answer to something that is not a question).
    BadChoice,
    /// A typed answer with nothing in it.
    Empty,
    /// A typed answer longer than `MAX_TYPED` characters.
    TooLong,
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
    /// You are on a break right now (the app tells the hub).
    away: bool,
    /// When your last break began.
    last_left: Option<Millis>,
    /// The welcome card is open: what happened while you were away.
    welcome: Option<Welcome>,
}

#[derive(Debug, Clone, Copy)]
struct Welcome {
    /// When the break began; `None` when you opened it yourself without a break before.
    away_since: Option<Millis>,
    /// Opened from the tray ("Where was I"), not by coming back.
    manual: bool,
}

/// The first 8 characters of an id: enough to tell sessions apart in the log.
fn short(id: &str) -> String {
    id.chars().take(8).collect()
}

impl Hub {
    pub fn new(desktop_roots: Vec<PathBuf>) -> Hub {
        Hub { sessions: HashMap::new(), held: HashMap::new(), alerts: HashMap::new(), list_open: false, desktop_roots, next_id: 0, log: None, away: false, last_left: None, welcome: None }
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
            in_app: in_app || prev.as_ref().map(|s| s.in_app).unwrap_or(false),
            desktop_id: entry.map(|e| e.id).or_else(|| prev.as_ref().and_then(|s| s.desktop_id.clone())),
            pid: event.pid.or_else(|| prev.as_ref().and_then(|s| s.pid)),
            seen_at: prev.as_ref().map(|s| s.seen_at).unwrap_or(0),
            live,
        };
        let mut session = session;
        match session.live.kind {
            LiveKind::Finished | LiveKind::Failed => {
                self.alerts.insert(session.id.clone(), now + ALERT_MS);
                // It slid in while you were at the PC: you saw it, so it is not news when you come back from a break.
                if !self.away {
                    session.seen_at = now;
                }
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

    /// You chose on the card. `choice` is "allow", "always" (when Claude Code offered a rule), "deny", or a question's
    /// option label.
    pub fn answer(&mut self, ask_id: &str, choice: &str, now: Millis) -> Result<(), AnswerError> {
        let (session_id, body, kept) = {
            let (s, a) = self.find_ask(ask_id).ok_or(AnswerError::Unknown)?;
            let ok = match a.kind {
                AskKind::Question => choice == "deny" || a.questions.first().map(|q| q.options.iter().any(|o| o == choice)).unwrap_or(false),
                _ => choice == "allow" || choice == "deny" || (choice == "always" && a.always.is_some()),
            };
            if !ok {
                return Err(AnswerError::BadChoice);
            }
            let kept = a.always.as_ref().filter(|_| choice == "always").map(|al| format!("{} ({})", al.rules.join(", "), al.destination));
            (s.id.clone(), a.reply(choice), kept)
        };
        if let Some(kept) = kept {
            // So you can find and take back what you let through: the log says what and where.
            self.note(&format!("always allowed from the card: {kept}"));
        }
        self.deliver(ask_id, &session_id, body, now)
    }

    /// You typed your own answer to a question on the card, as the app's "Other" takes one. Kept apart from `answer`
    /// so typing "allow" or "deny" is an answer like any other, never a decision.
    pub fn answer_text(&mut self, ask_id: &str, text: &str, now: Millis) -> Result<(), AnswerError> {
        let text = text.trim();
        let (session_id, body) = {
            let (s, a) = self.find_ask(ask_id).ok_or(AnswerError::Unknown)?;
            let q = match (a.kind, a.questions.first()) {
                (AskKind::Question, Some(q)) => q,
                _ => return Err(AnswerError::BadChoice),
            };
            if text.is_empty() {
                return Err(AnswerError::Empty);
            }
            if text.chars().count() > MAX_TYPED {
                return Err(AnswerError::TooLong);
            }
            (s.id.clone(), a.reply_answers(&[(q.text.clone(), text.to_string())]))
        };
        self.deliver(ask_id, &session_id, body, now)
    }

    /// Sends the reply to the hook that waits for it and settles the request.
    fn deliver(&mut self, ask_id: &str, session_id: &str, body: Vec<u8>, now: Millis) -> Result<(), AnswerError> {
        let sent = self.held.remove(ask_id).map(|tx| tx.send(body).is_ok()).unwrap_or(false);
        if let Some(s) = self.sessions.get_mut(session_id) {
            s.live.settle(ask_id, now);
            s.seen_at = now;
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
        self.mark_seen(session_id, crate::now_ms());
    }

    pub fn mark_seen(&mut self, session_id: &str, now: Millis) {
        if let Some(s) = self.sessions.get_mut(session_id) {
            s.seen_at = now;
        }
    }

    // Coming back from a break.

    /// The app says whether you are on a break.
    pub fn set_away(&mut self, away: bool) {
        self.away = away;
    }

    /// Changed since you last saw it, and recent enough to matter: finished, stopped, or waiting on you.
    fn is_news(&self, s: &Session, since: Millis) -> bool {
        s.live.kind != LiveKind::Working && s.live.at > s.seen_at && s.live.at >= since
    }

    /// You came back from a break that began at `left`. Opens the welcome card if anything changed meanwhile that you
    /// have not seen; true when it opened.
    pub fn came_back(&mut self, left: Option<Millis>, now: Millis) -> bool {
        self.away = false;
        self.last_left = left.or(self.last_left);
        let since = away::news_since(now, self.last_left);
        if !self.sessions.values().any(|s| self.is_news(s, since)) {
            return false;
        }
        self.welcome = Some(Welcome { away_since: left, manual: false });
        self.list_open = false;
        true
    }

    /// "Where was I": the welcome card on request, news or not.
    pub fn open_welcome(&mut self) {
        self.welcome = Some(Welcome { away_since: self.last_left, manual: true });
        self.list_open = false;
    }

    pub fn welcome_open(&self) -> bool {
        self.welcome.is_some()
    }

    /// The welcome card goes away; what it showed has been seen.
    pub fn close_welcome(&mut self, now: Millis) {
        if self.welcome.take().is_none() {
            return;
        }
        let shown: Vec<String> = self.welcome_sessions(now).iter().map(|s| s.id.clone()).collect();
        for id in shown {
            self.mark_seen(&id, now);
        }
    }

    /// The sessions on the welcome card: everything that moved since news starts, what needs you first, then what you
    /// have not seen, then the newest.
    fn welcome_sessions(&self, now: Millis) -> Vec<&Session> {
        let since = away::news_since(now, self.last_left);
        let mut list: Vec<&Session> =
            self.sessions.values().filter(|s| s.live.at >= since || s.live.kind == LiveKind::Asking).collect();
        list.sort_by(|a, b| {
            (b.live.kind == LiveKind::Asking)
                .cmp(&(a.live.kind == LiveKind::Asking))
                .then(self.is_news(b, since).cmp(&self.is_news(a, since)))
                .then(b.live.at.cmp(&a.live.at))
        });
        list.truncate(8);
        list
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
        // The app runs it, but its list is out of sight: bring the app forward, where the session is in its sidebar.
        if s.in_app {
            return Some(OpenTarget::Link(desktop::APP_LINK.into()));
        }
        s.cwd.clone().map(OpenTarget::Folder)
    }

    pub fn snapshot(&self, now: Millis) -> Snapshot {
        if let Some(w) = self.welcome {
            let since = away::news_since(now, self.last_left);
            let items = self
                .welcome_sessions(now)
                .into_iter()
                .map(|s| {
                    let mut item = self.item(s);
                    item.line = Some(away::line(s.live.kind, s.live.at, now, w.away_since, self.is_news(s, since)));
                    item.fresh = self.is_news(s, since);
                    item
                })
                .collect();
            let heading = if w.manual { "Where you left off" } else { "While you were away" };
            let note = w.away_since.filter(|_| !w.manual).map(|l| format!("Away for {}", away::span(l, now)));
            return Snapshot { mode: Mode::Welcome, heading: Some(heading.into()), note, items };
        }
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
        let heading = (mode == Mode::List).then(|| "Sessions".to_string());
        Snapshot { mode, heading, note: None, items: items.into_iter().map(|s| self.item(s)).collect() }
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
            line: None,
            fresh: false,
            in_app: s.in_app,
            can_open: s.in_app || s.cwd.is_some(),
            ask: ask.map(|a| AskView {
                id: a.id.clone(),
                kind: a.kind,
                title: a.title.clone(),
                subject: a.subject.clone(),
                answerable: a.answerable && self.held.contains_key(&a.id),
                options: if a.kind == AskKind::Question { a.questions.first().map(|q| q.options.clone()).unwrap_or_default() } else { vec![] },
                always: a.always.as_ref().map(Always::view),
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
    /// You came back from a break, or asked where you were.
    Welcome,
}

/// What the page draws. It never decides anything.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub mode: Mode,
    /// The card's heading, for the list and the welcome card.
    pub heading: Option<String>,
    /// A line beside the heading: how long you were away.
    pub note: Option<String>,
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
    /// On the welcome card: what happened, measured against when you left ("Finished 12m after you left").
    pub line: Option<String>,
    /// On the welcome card: changed since you last saw it.
    pub fresh: bool,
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
    /// The rule "Always allow" would keep, and where. Only on a permission request Claude Code offered one for.
    pub always: Option<AlwaysView>,
}
