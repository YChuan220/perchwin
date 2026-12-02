//! The Claude app's own list of its Code sessions. Port of `DesktopSessions` in Perch's SessionScan.swift.
//!
//! On a Mac the list is `~/Library/Application Support/Claude/claude-code-sessions/<account>/<org>/local_<id>.json`.
//! On Windows it is `%APPDATA%\Claude\claude-code-sessions\<account>\<org>\local_<id>.json`, except when the app is
//! installed as an MSIX package: Windows then redirects the app's writes to `%APPDATA%\Claude` into the package's own
//! folder, `%LOCALAPPDATA%\Packages\Claude_<publisher>\LocalCache\Roaming\Claude`, which other programs (PerchWin)
//! do not see at the usual path. So every place is read, and `PERCHWIN_CLAUDE_SESSIONS` can add another.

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
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut roots: Vec<PathBuf> = var("PERCHWIN_CLAUDE_SESSIONS").into_iter().collect();
    roots.extend(roots_in(var("APPDATA").as_deref(), var("LOCALAPPDATA").as_deref(), home_dir().as_deref()));
    roots
}

/// The candidate folders, given the user's Roaming and Local app data folders and home folder.
///
/// The app has moved its data over time (Roaming to Local), and an MSIX install redirects both into the package's
/// `LocalCache\Roaming` and `LocalCache\Local`. So every `Claude*` folder in each of those places is a candidate.
pub fn roots_in(appdata: Option<&Path>, localappdata: Option<&Path>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = vec![];
    if let Some(local) = localappdata {
        for pkg in children(&local.join("Packages"), "claude_") {
            bases.push(pkg.join("LocalCache").join("Local"));
            bases.push(pkg.join("LocalCache").join("Roaming"));
        }
    }
    bases.extend(localappdata.map(Path::to_path_buf));
    bases.extend(appdata.map(Path::to_path_buf));
    let mut roots: Vec<PathBuf> = vec![];
    for base in bases {
        // Claude, Claude-3p, AnthropicClaude...: the app's data folder under whichever name this version uses.
        let mut apps = children(&base, "claude");
        apps.extend(children(&base, "anthropicclaude"));
        if apps.is_empty() {
            apps.push(base.join("Claude"));
        }
        roots.extend(apps.into_iter().map(|a| a.join("claude-code-sessions")));
    }
    if let Some(home) = home {
        roots.push(home.join("Library/Application Support/Claude/claude-code-sessions"));
    }
    roots.dedup();
    roots
}

/// Folders in `dir` whose names start with `prefix` (ignoring case), sorted.
fn children(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<PathBuf> = read
        .flatten()
        .filter(|e| e.path().is_dir() && e.file_name().to_string_lossy().to_lowercase().starts_with(prefix))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// The roots that exist. Empty means PerchWin cannot tell which sessions the Claude app runs from its list.
pub fn existing_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    roots.iter().filter(|r| r.is_dir()).cloned().collect()
}

/// Every session listed under any of `roots`; the first root that lists a session wins.
pub fn index_all(roots: &[PathBuf]) -> HashMap<String, Entry> {
    let mut out = HashMap::new();
    for r in roots {
        walk(r, 0, &mut out);
    }
    out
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
        } else if name.starts_with("local_") && (name.ends_with(".json") || name.ends_with(".json.tmp")) {
            // Some Windows builds of the app left its files as `.json.tmp`; they read the same.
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

/// The link that brings the Claude app forward, for a session whose id PerchWin does not know.
pub const APP_LINK: &str = "claude://";

/// The link that opens a session in the Claude app.
pub fn open_link(desktop_id: &str) -> String {
    let id = if desktop_id.starts_with("local_") { desktop_id.to_string() } else { format!("local_{desktop_id}") };
    format!("claude://code/continue?session={id}")
}
