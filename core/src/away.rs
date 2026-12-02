//! Telling when you stepped away and came back, and how to say what happened meanwhile.
//! Port of Perch's `ActivityMonitor` (the break) and `WhileAway` / `RelativeTime.away` (Transcript.swift).

use crate::Millis;

const MINUTE: Millis = 60_000;
const DAY: Millis = 86_400_000;

/// Watches how long since your last input, a tick every couple of seconds, and says once when you come back.
#[derive(Debug, Clone)]
pub struct AwayTracker {
    /// How long without input counts as a break. 0: breaks are never noticed.
    pub threshold: Millis,
    armed: bool,
    away_since: Option<Millis>,
    last_tick: Option<Millis>,
}

impl AwayTracker {
    pub fn new(threshold: Millis) -> AwayTracker {
        AwayTracker { threshold, armed: false, away_since: None, last_tick: None }
    }

    /// You are away right now (a break is under way).
    pub fn is_away(&self) -> bool {
        self.armed
    }

    /// One look at the idle counter. `idle` is how long since your last input. Returns `Some(when you left)` the moment
    /// you come back from a break.
    pub fn tick(&mut self, now: Millis, idle: Millis) -> Option<Millis> {
        let last = self.last_tick.replace(now);
        if self.threshold == 0 {
            self.armed = false;
            return None;
        }
        // The PC slept: no ticks ran. Asleep as long as a break is a break, even if waking it was input.
        if let Some(t) = last {
            if now.saturating_sub(t) >= self.threshold && !self.armed {
                self.armed = true;
                self.away_since = Some(t);
            }
        }
        if idle >= self.threshold {
            if !self.armed {
                self.away_since = Some(now.saturating_sub(idle));
            }
            self.armed = true;
            None
        } else if self.armed && idle < 3_000 {
            self.armed = false;
            self.away_since.take().or(Some(now))
        } else {
            None
        }
    }
}

/// Where news starts: everything since you last left, and everything from the last day. Before that is history.
pub fn news_since(now: Millis, last_left: Option<Millis>) -> Millis {
    let day_ago = now.saturating_sub(DAY);
    last_left.map(|l| l.min(day_ago)).unwrap_or(day_ago)
}

/// "4m", "2h 15m", "6h", "3d": one short span.
pub fn span(from: Millis, to: Millis) -> String {
    let s = to.saturating_sub(from) / 1000;
    if s < 90 {
        return "1m".into();
    }
    if s < 3600 {
        return format!("{}m", s / 60);
    }
    if s < 86_400 {
        let (h, m) = (s / 3600, (s % 3600) / 60);
        return if h < 6 && m > 0 { format!("{h}h {m}m") } else { format!("{h}h") };
    }
    format!("{}d", s / 86_400)
}

/// What a session's row says above its title: what happened, measured against when you left.
/// `kind` is the session's status; `fresh`: you have not seen it since it changed.
pub fn line(kind: crate::live::Kind, last_active: Millis, now: Millis, away_since: Option<Millis>, fresh: bool) -> String {
    use crate::live::Kind;
    // One unit ("4h", not "4h 41m"): the line shares the row with the title.
    let full = span(last_active, now);
    let ago = full.split(' ').next().unwrap_or("").to_string();
    let recent = now.saturating_sub(last_active) < 90_000;
    if kind == Kind::Working {
        return "Working now".into();
    }
    if let Some(left) = away_since.filter(|l| last_active > *l) {
        let after = if last_active - left < 90_000 { "just after you left".to_string() } else { format!("{} after you left", span(left, last_active)) };
        return match kind {
            Kind::Asking => format!("Waiting on you for {ago}"),
            Kind::Finished => format!("Finished {after}"),
            _ => format!("Stopped {after}"),
        };
    }
    match kind {
        Kind::Asking => format!("Waiting on you for {ago}"),
        Kind::Finished if fresh => {
            if recent { "Finished just now".into() } else { format!("Finished {ago} ago") }
        }
        _ => {
            if recent { "Just now".into() } else { format!("{ago} ago") }
        }
    }
}

/// The break lengths you can pick, in minutes. 0 turns the welcome card off.
pub const WELCOME_CHOICES: [u32; 4] = [10, 20, 60, 0];

pub fn minutes(m: u32) -> Millis {
    m as Millis * MINUTE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::Kind;

    const M: Millis = MINUTE;

    #[test]
    fn a_break_is_noticed_once_you_are_back() {
        let mut t = AwayTracker::new(10 * M);
        let t0 = 1_000 * M;
        assert_eq!(t.tick(t0, 0), None);
        assert_eq!(t.tick(t0 + 5 * M, 5 * M), None);
        assert!(!t.is_away());
        assert_eq!(t.tick(t0 + 12 * M, 12 * M), None);
        assert!(t.is_away());
        assert_eq!(t.tick(t0 + 40 * M, 40 * M), None);
        // Back: the first input. When you left is the last input before the break.
        assert_eq!(t.tick(t0 + 41 * M, 1_000), Some(t0));
        assert!(!t.is_away());
        assert_eq!(t.tick(t0 + 41 * M + 2_000, 1_000), None, "only once");
    }

    #[test]
    fn a_short_pause_is_not_a_break() {
        let mut t = AwayTracker::new(10 * M);
        assert_eq!(t.tick(0, 0), None);
        assert_eq!(t.tick(9 * M, 9 * M), None);
        assert_eq!(t.tick(9 * M + 2_000, 0), None);
    }

    #[test]
    fn a_long_sleep_is_a_break_even_when_waking_was_input() {
        let mut t = AwayTracker::new(10 * M);
        assert_eq!(t.tick(0, 0), None);
        // No ticks for an hour (the PC slept); waking it was a key press, so idle is already small.
        assert_eq!(t.tick(60 * M, 500), Some(0));
        // A short nap is not.
        assert_eq!(t.tick(63 * M, 0), None);
    }

    #[test]
    fn off_means_never() {
        let mut t = AwayTracker::new(0);
        assert_eq!(t.tick(0, 0), None);
        assert_eq!(t.tick(60 * M, 60 * M), None);
        assert_eq!(t.tick(61 * M, 0), None);
    }

    #[test]
    fn news_starts_when_you_left_or_a_day_ago() {
        let now = 10 * DAY;
        assert_eq!(news_since(now, None), now - DAY);
        assert_eq!(news_since(now, Some(now - 2 * DAY)), now - 2 * DAY);
        assert_eq!(news_since(now, Some(now - 30 * M)), now - DAY);
    }

    #[test]
    fn spans_read_short() {
        assert_eq!(span(0, 30_000), "1m");
        assert_eq!(span(0, 25 * M), "25m");
        assert_eq!(span(0, 135 * M), "2h 15m");
        assert_eq!(span(0, 7 * 60 * M), "7h");
        assert_eq!(span(0, 3 * DAY), "3d");
    }

    #[test]
    fn lines_measure_against_when_you_left() {
        let left = 100 * M;
        let now = 160 * M;
        assert_eq!(line(Kind::Finished, left + 30_000, now, Some(left), true), "Finished just after you left");
        assert_eq!(line(Kind::Finished, left + 12 * M, now, Some(left), true), "Finished 12m after you left");
        assert_eq!(line(Kind::Asking, left + 20 * M, now, Some(left), true), "Waiting on you for 40m");
        assert_eq!(line(Kind::Failed, left + 5 * M, now, Some(left), true), "Stopped 5m after you left");
        assert_eq!(line(Kind::Working, left + 5 * M, now, Some(left), true), "Working now");
        // Before you left: an age.
        assert_eq!(line(Kind::Finished, left - 10 * M, now, Some(left), true), "Finished 1h ago");
        assert_eq!(line(Kind::Finished, now - 10_000, now, None, true), "Finished just now");
        assert_eq!(line(Kind::Finished, now - 30 * M, now, None, false), "30m ago");
    }
}
