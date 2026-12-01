//! The latest thing a session's hooks said. Port of `LiveStatus` in Perch's LiveStatus.swift.

use crate::ask::Ask;
use crate::event::{HookEvent, Kind as EventKind};
use crate::Millis;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Working,
    Finished,
    Asking,
    Stopped,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveStatus {
    pub kind: Kind,
    pub at: Millis,
    /// Open requests, oldest first. The card shows the newest.
    pub asks: Vec<Ask>,
    /// The agent's last reply, when the turn finished.
    pub outcome: Option<String>,
}

impl LiveStatus {
    pub fn new(kind: Kind, at: Millis) -> LiveStatus {
        LiveStatus { kind, at, asks: vec![], outcome: None }
    }

    /// Folds one event into the session's state. Anything that moves the turn along settles the open requests.
    pub fn apply(e: &HookEvent, s: Option<LiveStatus>) -> LiveStatus {
        let mut s = s.unwrap_or_else(|| LiveStatus::new(Kind::Working, e.at));
        // A helper's tool call settles only what that helper asked: helpers at work in the background never answer the
        // question the session itself asks. With nothing left open, the session is at work (its helpers are).
        if let (EventKind::ToolRan { .. }, Some(h)) = (&e.kind, &e.helper) {
            s.asks.retain(|a| a.helper.as_ref() != Some(h));
            if s.asks.is_empty() {
                s.kind = Kind::Working;
                s.at = e.at;
            }
            return s;
        }
        s.at = e.at;
        match &e.kind {
            EventKind::Started => {
                s.kind = Kind::Working;
                s.asks.clear();
                s.outcome = None;
            }
            EventKind::ToolRan { .. } => {
                // OpenCode runs other tools while a request waits on you, and says when each one is answered.
                s.asks.retain(|a| a.agent == "opencode" && a.answerable);
                s.kind = if s.asks.is_empty() { Kind::Working } else { Kind::Asking };
            }
            EventKind::Asks(a) => {
                s.asks.retain(|x| x.id != a.id);
                s.asks.push(a.clone());
                s.kind = Kind::Asking;
            }
            EventKind::Finished { message } => {
                s.kind = Kind::Finished;
                s.asks.clear();
                s.outcome = message.clone();
            }
            EventKind::Failed => {
                s.kind = Kind::Failed;
                s.asks.clear();
            }
            EventKind::Interrupted => {
                s.kind = Kind::Stopped;
                s.asks.clear();
            }
        }
        s
    }

    /// A request was answered (here or in the app) or abandoned.
    pub fn settle(&mut self, ask_id: &str, at: Millis) {
        if !self.asks.iter().any(|a| a.id == ask_id) {
            return;
        }
        self.asks.retain(|a| a.id != ask_id);
        if self.asks.is_empty() && self.kind == Kind::Asking {
            self.kind = Kind::Working;
            self.at = at;
        }
    }
}
