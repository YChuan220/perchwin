//! The Claude app's own list of its Code sessions. Port of `DesktopSessions` in Perch's SessionScan.swift.
//!
//! On a Mac the list is `~/Library/Application Support/Claude/claude-code-sessions/<account>/<org>/local_<id>.json`.
//! On Windows the app keeps its data in `%APPDATA%\Claude`, so the list is expected at
//! `%APPDATA%\Claude\claude-code-sessions`. That path is not yet confirmed on a real Windows machine, so the walk below
//! does not insist on the account/org nesting, and `PERCHWIN_CLAUDE_SESSIONS` can point it elsewhere.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The app's own id ("local_..."), which its links open.
    pub id: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub archived: bool,
}

/// Where the Claude app may keep its list of Code sessions, most likely first.
pub fn default_roots() -> Vec<PathBuf> {
    let mut roots = vec![];
    if let Ok(p) = std::env::var("PERCHWIN_CLAUDE_SESSIONS") {
        roots.push(PathBuf::from(p));
    }
    for var in ["APPDATA", "LOCALAPPDATA"] {
        if let Ok(base) = std::env::var(var) {
            roots.push(Path::new(&base).join("Claude").join("claude-code-sessions"));
        }
    }
    if let Some(home) = home_dir() {
        roots.push(home.join("Library/Application Support/Claude/claude-code-sessions"));
    }
    roots
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// The first root that exists, if any. `None` means PerchWin cannot tell which sessions the Claude app runs.
pub fn existing_root(roots: &[PathBuf]) -> Option<PathBuf> {
    roots.iter().find(|r| r.is_dir()).cloned()
}

/// Every session the app lists under `root`, keyed by the Claude Code session id (the app calls it `cliSessionId`),
/// which is the `session_id` hooks send.
pub fn index(root: &Path) -> HashMap<String, Entry> {
    let mut out = HashMap::new();
    walk(root, 0, &mut out);
    out
}

fn walk(dir: &Path, depth: usize, out: &mut HashMap<String, Entry>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for item in read.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if depth < 3 {
                walk(&path, depth + 1, out);
            }
        } else if name.starts_with("local_") && name.ends_with(".json") {
            if let Some((cli, e)) = read_entry(&path) {
                out.entry(cli).or_insert(e);
            }
        }
    }
}

fn read_entry(path: &Path) -> Option<(String, Entry)> {
    let data = std::fs::read(path).ok()?;
    let o: serde_json::Value = serde_json::from_slice(&data).ok()?;
    let s = |k: &str| o.get(k).and_then(|v| v.as_str()).map(String::from);
    let cli = s("cliSessionId")?;
    let id = s("sessionId")?;
    // A side chat (`btw`) copies its session's transcript: it gets no row of its own.
    let side = o.pointer("/spawnedFrom/btw").and_then(|v| v.as_bool()).unwrap_or(false);
    let archived = o.get("isArchived").and_then(|v| v.as_bool()).unwrap_or(false) || side;
    Some((cli, Entry { id, title: s("title"), cwd: s("cwd"), archived }))
}

/// The link that opens a session in the Claude app.
pub fn open_link(desktop_id: &str) -> String {
    let id = if desktop_id.starts_with("local_") { desktop_id.to_string() } else { format!("local_{desktop_id}") };
    format!("claude://code/continue?session={id}")
}
