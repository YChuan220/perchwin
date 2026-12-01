//! The agents PerchWin knows, from Perch's `Agent.swift`. Only Claude Code is wired up for now; the others are here so
//! asks from them read right when they are added.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Agent {
    pub id: &'static str,
    pub name: &'static str,
    pub short: &'static str,
    /// PerchWin can allow or deny its requests from the card.
    pub answers_from_notch: bool,
    /// Its questions can be answered from the card even where its approvals cannot. `None`: as `answers_from_notch`.
    pub questions_from_notch: Option<bool>,
}

impl Agent {
    pub const CLAUDE: Agent = Agent { id: "claude", name: "Claude Code", short: "Claude", answers_from_notch: true, questions_from_notch: None };
    pub const CODEX: Agent = Agent { id: "codex", name: "Codex", short: "Codex", answers_from_notch: false, questions_from_notch: None };
    pub const OPENCODE: Agent = Agent { id: "opencode", name: "OpenCode", short: "OpenCode", answers_from_notch: true, questions_from_notch: None };
    pub const PI: Agent = Agent { id: "pi", name: "pi", short: "pi", answers_from_notch: false, questions_from_notch: None };
    pub const CURSOR: Agent = Agent { id: "cursor", name: "Cursor", short: "Cursor", answers_from_notch: true, questions_from_notch: None };

    pub const ALL: [Agent; 5] = [Agent::CLAUDE, Agent::CODEX, Agent::OPENCODE, Agent::PI, Agent::CURSOR];

    /// The agent with this id; an unknown id reads as Claude, as in Perch.
    pub fn of(id: &str) -> Agent {
        Agent::ALL.into_iter().find(|a| a.id == id).unwrap_or(Agent::CLAUDE)
    }

    pub fn known(id: &str) -> bool {
        Agent::ALL.iter().any(|a| a.id == id)
    }

    pub fn answers_questions(&self) -> bool {
        self.questions_from_notch.unwrap_or(self.answers_from_notch)
    }
}
