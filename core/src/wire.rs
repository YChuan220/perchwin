//! What a hook sends PerchWin over the pipe, and how it is read.
//!
//! Perch's hook is a shell script that posts HTTP over a Unix socket with curl. On Windows there is no `/bin/sh` or
//! `--unix-socket` to count on, so PerchWin's own executable is the hook (`perchwin.exe hook claude Stop`): it reads the
//! hook's JSON from stdin, sends one line to the pipe, and prints whatever comes back. An empty answer means "no
//! decision": the agent's own prompt decides.

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// The most a request may be. A hook body with a large tool input (a long file write) can be a few MB.
pub const MAX_REQUEST: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub agent: String,
    pub event: String,
    /// The hook's parent process: the agent that ran it.
    #[serde(default)]
    pub pid: Option<u32>,
    /// `CLAUDE_CODE_ENTRYPOINT` as the hook saw it: `claude-desktop` for a session the Claude app runs.
    #[serde(default)]
    pub entrypoint: Option<String>,
    /// The hook's JSON, as the agent wrote it.
    pub body: String,
}

impl Request {
    /// One line: the request as JSON, then a newline.
    pub fn to_line(&self) -> Vec<u8> {
        let mut v = serde_json::to_vec(self).unwrap_or_default();
        v.push(b'\n');
        v
    }
}

/// The pipe's name for this user, so two people signed in to one PC do not talk to each other's PerchWin.
pub fn pipe_name(user: &str) -> String {
    let safe: String = user.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    format!(r"\\.\pipe\perchwin-{safe}")
}

/// Reads one request line. `None` when the line is missing, too long, or not a request.
pub async fn read_request<R: AsyncBufRead + Unpin>(r: &mut R) -> Option<Request> {
    let mut line = Vec::new();
    loop {
        let buf = r.fill_buf().await.ok()?;
        if buf.is_empty() {
            break;
        }
        if let Some(i) = buf.iter().position(|b| *b == b'\n') {
            line.extend_from_slice(&buf[..i]);
            r.consume(i + 1);
            break;
        }
        let n = buf.len();
        line.extend_from_slice(buf);
        r.consume(n);
        if line.len() > MAX_REQUEST {
            return None;
        }
    }
    serde_json::from_slice(&line).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_request_goes_over_one_line() {
        let req = Request { agent: "claude".into(), event: "Stop".into(), pid: Some(7), entrypoint: None, body: "{\"a\":\"line\\nbreak\"}".into() };
        let bytes = req.to_line();
        assert_eq!(bytes.iter().filter(|b| **b == b'\n').count(), 1);
        let mut r = tokio::io::BufReader::new(&bytes[..]);
        assert_eq!(read_request(&mut r).await, Some(req));
    }

    #[test]
    fn pipe_names_are_safe() {
        assert_eq!(pipe_name("Felix Chen"), r"\\.\pipe\perchwin-Felix_Chen");
    }
}
