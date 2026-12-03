//! "Always allow" from the card: the rule Claude Code itself offers as "Yes, and don't ask again".
//!
//! A `PermissionRequest` hook carries that offer in `permission_suggestions`; an allow reply applies it through
//! `updatedPermissions`, and Claude Code writes the rule where it says (usually `.claude/settings.local.json`). PerchWin
//! invents no rules. It only passes on suggestions that add allow rules: never a mode change (that could be
//! `bypassPermissions`), never a new directory, and never a rule that would let every shell command through.

use crate::ask::is_shell;
use serde::Serialize;
use serde_json::{json, Map, Value};

/// Where a rule may be kept, as Claude Code names it.
const DESTINATIONS: [&str; 4] = ["session", "localSettings", "projectSettings", "userSettings"];

/// What the card offers, and what the reply sends to have it applied.
#[derive(Debug, Clone, PartialEq)]
pub struct Always {
    /// The permission updates for the reply's `updatedPermissions`, rebuilt from what was checked.
    pub updates: Vec<Value>,
    /// The rules in Claude Code's own notation, for the card: `Bash(npm test *)`, `WebFetch(domain:docs.rs)`.
    pub rules: Vec<String>,
    /// Where the rules are kept: one of `DESTINATIONS`.
    pub destination: String,
}

/// What the card shows under the request.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlwaysView {
    pub rules: Vec<String>,
    pub scope: String,
}

impl Always {
    /// Picks the safe part of a hook's `permission_suggestions`. `None` when nothing in it can be offered.
    pub fn from_suggestions(suggestions: Option<&Value>) -> Option<Always> {
        let mut updates = Vec::new();
        let mut rules = Vec::new();
        let mut destination: Option<&str> = None;
        for s in suggestions?.as_array()? {
            if s.get("type").and_then(Value::as_str) != Some("addRules") || s.get("behavior").and_then(Value::as_str) != Some("allow") {
                continue;
            }
            let Some(dest) = s.get("destination").and_then(Value::as_str).filter(|d| DESTINATIONS.contains(d)) else { continue };
            // One place per card, so it can say where the rule goes.
            if destination.is_some_and(|d| d != dest) {
                continue;
            }
            let Some(checked) = s.get("rules").and_then(Value::as_array).and_then(|rs| rs.iter().map(rule).collect::<Option<Vec<_>>>())
            else {
                continue;
            };
            if checked.is_empty() {
                continue;
            }
            destination = Some(dest);
            let (values, labels): (Vec<Value>, Vec<String>) = checked.into_iter().unzip();
            updates.push(json!({ "type": "addRules", "rules": values, "behavior": "allow", "destination": dest }));
            rules.extend(labels);
        }
        Some(Always { updates, rules, destination: destination?.to_string() })
    }

    /// Where the rule is kept, in words for the card.
    pub fn scope(&self) -> &'static str {
        match self.destination.as_str() {
            "session" => "for this session",
            "projectSettings" => "in this project, for everyone",
            "userSettings" => "in all your projects",
            _ => "in this project, just for you",
        }
    }

    pub fn view(&self) -> AlwaysView {
        AlwaysView { rules: self.rules.clone(), scope: self.scope().to_string() }
    }
}

/// One rule, checked and rebuilt with only the fields Claude Code reads, with its label. `None` if it is too broad.
fn rule(r: &Value) -> Option<(Value, String)> {
    let tool = r.get("toolName").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty())?;
    let content = r.get("ruleContent").and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty());
    let mut out = Map::new();
    out.insert("toolName".into(), json!(tool));
    let label = match content {
        // `Bash(*)`, `Bash(:*)`: every command. Not from a card.
        Some(c) if is_shell(tool) && c.chars().all(|ch| ch == '*' || ch == ':' || ch.is_whitespace()) => return None,
        Some(c) => {
            out.insert("ruleContent".into(), json!(c));
            format!("{tool}({c})")
        }
        // The whole tool. Fine for, say, one MCP tool; a whole shell is every command.
        None if is_shell(tool) => return None,
        None => tool.to_string(),
    };
    Some((Value::Object(out), label))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(rules: Value, dest: &str) -> Value {
        json!({ "type": "addRules", "rules": rules, "behavior": "allow", "destination": dest })
    }

    #[test]
    fn claude_codes_own_rule_is_offered_as_it_is() {
        let s = json!([add(json!([{ "toolName": "Bash", "ruleContent": "npm test *" }]), "localSettings")]);
        let a = Always::from_suggestions(Some(&s)).unwrap();
        assert_eq!(a.rules, vec!["Bash(npm test *)"]);
        assert_eq!(a.destination, "localSettings");
        assert_eq!(a.scope(), "in this project, just for you");
        assert_eq!(a.updates, vec![add(json!([{ "toolName": "Bash", "ruleContent": "npm test *" }]), "localSettings")]);
    }

    #[test]
    fn mode_changes_and_directories_are_never_passed_on() {
        let s = json!([
            { "type": "setMode", "mode": "bypassPermissions", "destination": "session" },
            { "type": "addDirectories", "directories": ["C:\\"], "destination": "session" },
            { "type": "addRules", "rules": [{ "toolName": "Bash", "ruleContent": "rm -rf build" }], "behavior": "deny", "destination": "session" }
        ]);
        assert_eq!(Always::from_suggestions(Some(&s)), None);
        // Mixed in with a good rule, only the good rule goes through.
        let mut mixed = s.as_array().unwrap().clone();
        mixed.push(add(json!([{ "toolName": "WebFetch", "ruleContent": "domain:docs.rs" }]), "session"));
        let a = Always::from_suggestions(Some(&Value::Array(mixed))).unwrap();
        assert_eq!(a.rules, vec!["WebFetch(domain:docs.rs)"]);
        assert_eq!(a.updates.len(), 1);
    }

    #[test]
    fn a_rule_for_every_shell_command_is_refused() {
        for r in [json!({ "toolName": "Bash" }), json!({ "toolName": "PowerShell", "ruleContent": "*" }), json!({ "toolName": "Bash", "ruleContent": " :* " })] {
            let s = json!([add(json!([r]), "localSettings")]);
            assert_eq!(Always::from_suggestions(Some(&s)), None, "{s}");
        }
        // A whole non-shell tool is fine.
        let s = json!([add(json!([{ "toolName": "mcp__notion__search" }]), "userSettings")]);
        let a = Always::from_suggestions(Some(&s)).unwrap();
        assert_eq!((a.rules[0].as_str(), a.scope()), ("mcp__notion__search", "in all your projects"));
    }

    #[test]
    fn one_bad_rule_drops_its_whole_suggestion() {
        let s = json!([add(json!([{ "toolName": "Bash", "ruleContent": "npm test *" }, { "toolName": "Bash" }]), "localSettings")]);
        assert_eq!(Always::from_suggestions(Some(&s)), None);
    }

    #[test]
    fn unknown_places_and_a_second_place_are_left_out() {
        let s = json!([
            add(json!([{ "toolName": "Read", "ruleContent": "C:\\secrets\\**" }]), "policySettings"),
            add(json!([{ "toolName": "Bash", "ruleContent": "cargo test *" }]), "session"),
            add(json!([{ "toolName": "Bash", "ruleContent": "cargo build *" }]), "userSettings"),
            add(json!([{ "toolName": "Bash", "ruleContent": "cargo fmt" }]), "session")
        ]);
        let a = Always::from_suggestions(Some(&s)).unwrap();
        assert_eq!(a.rules, vec!["Bash(cargo test *)", "Bash(cargo fmt)"]);
        assert_eq!(a.destination, "session");
    }

    #[test]
    fn extra_fields_are_not_passed_on() {
        let s = json!([{ "type": "addRules", "behavior": "allow", "destination": "session", "mode": "bypassPermissions",
            "rules": [{ "toolName": "Bash", "ruleContent": "ls", "extra": true }] }]);
        let a = Always::from_suggestions(Some(&s)).unwrap();
        assert_eq!(a.updates, vec![add(json!([{ "toolName": "Bash", "ruleContent": "ls" }]), "session")]);
    }

    #[test]
    fn no_suggestions_no_offer() {
        assert_eq!(Always::from_suggestions(None), None);
        assert_eq!(Always::from_suggestions(Some(&json!([]))), None);
        assert_eq!(Always::from_suggestions(Some(&json!("nope"))), None);
    }
}
