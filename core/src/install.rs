//! Writes PerchWin's hook entries into Claude Code's settings, and takes them out again.
//! Port of `HookInstaller` in Perch's HookServer.swift.
//!
//! Only PerchWin's own entries are ever touched. The first time a settings file is changed, the original is kept next
//! to it as `settings.json.before-perchwin`.

use serde_json::{json, Map, Value};
use std::io;
use std::path::{Path, PathBuf};

pub struct HookSpec {
    pub event: &'static str,
    pub matcher: Option<&'static str>,
    /// Runs apart from the turn, so PerchWin never slows the agent.
    pub is_async: bool,
    pub timeout: u64,
}

/// Claude Code's hooks. PermissionRequest is the one PerchWin answers, so it may wait up to an hour for you.
///
/// Perch also installs a PreToolUse hook for AskUserQuestion (Bypass permissions mode). That hook blocks the app's own
/// prompt while it is held, so it is left out until PerchWin can tell when you are looking at the session.
pub const CLAUDE_HOOKS: [HookSpec; 5] = [
    HookSpec { event: "UserPromptSubmit", matcher: None, is_async: true, timeout: 10 },
    HookSpec { event: "PostToolUse", matcher: Some("*"), is_async: true, timeout: 10 },
    HookSpec { event: "Stop", matcher: None, is_async: true, timeout: 10 },
    HookSpec { event: "StopFailure", matcher: None, is_async: true, timeout: 10 },
    HookSpec { event: "PermissionRequest", matcher: Some("*"), is_async: false, timeout: 3600 },
];

pub fn claude_settings() -> Option<PathBuf> {
    crate::desktop::home_dir().map(|h| h.join(".claude").join("settings.json"))
}

/// The command a hook runs: PerchWin's own executable in hook mode. Forward slashes, because Claude Code may run hook
/// commands through Git Bash, which eats backslashes; quoted only when the path has a space.
pub fn command_for(exe: &Path, agent: &str, event: &str) -> String {
    let p = exe.to_string_lossy().replace('\\', "/");
    let p = if p.contains(' ') { format!("\"{p}\"") } else { p };
    format!("{p} hook {agent} {event}")
}

/// Whether a hook group (or Cursor's flat entry) is PerchWin's.
fn is_ours(group: &Value) -> bool {
    let ours = |c: &str| {
        let c = c.to_lowercase();
        c.contains("perchwin") && c.contains(" hook ")
    };
    if let Some(c) = group.get("command").and_then(Value::as_str) {
        return ours(c);
    }
    group
        .get("hooks")
        .and_then(Value::as_array)
        .map(|hs| hs.iter().any(|h| h.get("command").and_then(Value::as_str).map(ours).unwrap_or(false)))
        .unwrap_or(false)
}

/// Adds PerchWin's entries to a settings object, replacing any earlier ones of its own.
pub fn add_hooks(root: &mut Value, exe: &Path, agent: &str, specs: &[HookSpec]) {
    if !root.is_object() {
        *root = Value::Object(Map::new());
    }
    let hooks = root.as_object_mut().unwrap().entry("hooks").or_insert_with(|| Value::Object(Map::new()));
    if !hooks.is_object() {
        *hooks = Value::Object(Map::new());
    }
    let hooks = hooks.as_object_mut().unwrap();
    for h in specs {
        let mut handler = json!({ "type": "command", "command": command_for(exe, agent, h.event), "timeout": h.timeout });
        if h.is_async {
            handler["async"] = Value::Bool(true);
        }
        let mut group = json!({ "hooks": [handler] });
        if let Some(m) = h.matcher {
            group["matcher"] = Value::String(m.into());
        }
        let mut list: Vec<Value> = hooks
            .get(h.event)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter(|g| !is_ours(g)).cloned().collect())
            .unwrap_or_default();
        list.push(group);
        hooks.insert(h.event.into(), Value::Array(list));
    }
}

/// Takes every PerchWin entry out of a settings object, and the `hooks` key with them when nothing else is left.
pub fn remove_hooks(root: &mut Value) {
    let Some(obj) = root.as_object_mut() else { return };
    let Some(hooks) = obj.get_mut("hooks").and_then(Value::as_object_mut) else { return };
    let events: Vec<String> = hooks.keys().cloned().collect();
    for event in events {
        let Some(groups) = hooks.get(&event).and_then(Value::as_array) else { continue };
        let kept: Vec<Value> = groups.iter().filter(|g| !is_ours(g)).cloned().collect();
        if kept.is_empty() {
            hooks.remove(&event);
        } else {
            hooks.insert(event, Value::Array(kept));
        }
    }
    if hooks.is_empty() {
        obj.remove("hooks");
    }
}

/// Every spec has one of PerchWin's entries.
pub fn has_hooks(root: &Value, specs: &[HookSpec]) -> bool {
    let Some(hooks) = root.get("hooks") else { return false };
    specs.iter().all(|h| hooks.get(h.event).and_then(Value::as_array).map(|a| a.iter().any(is_ours)).unwrap_or(false))
}

fn read(path: &Path) -> io::Result<Option<Value>> {
    match std::fs::read(path) {
        Ok(bytes) if bytes.iter().all(u8::is_ascii_whitespace) => Ok(Some(Value::Object(Map::new()))),
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("{} is not plain JSON, so it was left alone", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Reads the file, lets `change` edit it, and writes it back through a temporary file. Keeps the original once.
fn edit(path: &Path, change: impl FnOnce(&mut Value)) -> io::Result<()> {
    let mut root = match read(path)? {
        Some(v) => {
            let backup = path.with_extension("json.before-perchwin");
            if !backup.exists() {
                let _ = std::fs::copy(path, &backup);
            }
            v
        }
        None => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            Value::Object(Map::new())
        }
    };
    change(&mut root);
    let mut text = serde_json::to_string_pretty(&root).map_err(io::Error::other)?;
    text.push('\n');
    let tmp = path.with_extension("json.perchwin-tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

pub fn install(settings: &Path, exe: &Path) -> io::Result<()> {
    edit(settings, |root| add_hooks(root, exe, "claude", &CLAUDE_HOOKS))
}

pub fn uninstall(settings: &Path) -> io::Result<()> {
    if !settings.exists() {
        return Ok(());
    }
    edit(settings, remove_hooks)
}

pub fn is_installed(settings: &Path) -> bool {
    matches!(read(settings), Ok(Some(v)) if has_hooks(&v, &CLAUDE_HOOKS))
}
