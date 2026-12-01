//! Small text helpers from Perch's `Recap` (Transcript.swift).

/// Clips `s` to `n` characters, at a word boundary when one is near the end, with an ellipsis.
pub fn clip(s: &str, n: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= n {
        return t.to_string();
    }
    let mut cut: String = t.chars().take(n.saturating_sub(1)).collect();
    if let Some(space) = cut.rfind(' ') {
        if cut[..space].chars().count() > n * 6 / 10 {
            cut.truncate(space);
        }
    }
    let trimmed = cut.trim_matches(|c: char| " ,;:-".contains(c));
    format!("{trimmed}\u{2026}")
}

/// The last part of a path, Windows or Unix style: `C:\a\b\Settings.rs` and `/a/b/Settings.rs` both give `Settings.rs`.
pub fn file_name(path: &str) -> &str {
    let p = path.trim_end_matches(['/', '\\']);
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

/// A short line from what the agent said at the end of its turn: the first real paragraph, without markdown marks or code.
///
/// Perch's `Recap.outcome` also looks for a "Summary" section and drops filler openers; that comes later.
pub fn outcome(text: Option<&str>) -> Option<String> {
    let text = text?.trim();
    if text.is_empty() {
        return None;
    }
    let fences = regex::Regex::new(r"```[\s\S]*?(```|$)").unwrap();
    let s = fences.replace_all(text, "\n\n").replace("**", "").replace("__", "");
    let line = s
        .split('\n')
        .map(|l| l.trim().trim_start_matches(|c: char| "#>-*\u{2022} ".contains(c)).trim())
        .find(|l| !l.is_empty())?;
    Some(clip(line, 160))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_at_a_word() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("the quick brown fox jumps over", 20), "the quick brown\u{2026}");
        assert_eq!(clip("abcdefghijklmnop", 10), "abcdefghi\u{2026}");
    }

    #[test]
    fn file_names_on_both_systems() {
        assert_eq!(file_name(r"C:\Users\felix\site\index.html"), "index.html");
        assert_eq!(file_name("/a/b/Settings.swift"), "Settings.swift");
        assert_eq!(file_name(r"C:\Users\felix\site\"), "site");
    }

    #[test]
    fn outcome_is_the_first_real_line() {
        assert_eq!(outcome(Some("## Done\n\nThe build passes.")).as_deref(), Some("Done"));
        assert_eq!(outcome(Some("```\ncode\n```\n**Fixed** the hero.")).as_deref(), Some("Fixed the hero."));
        assert_eq!(outcome(Some("  ")), None);
        assert_eq!(outcome(None), None);
    }
}
