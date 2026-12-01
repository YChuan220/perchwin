//! Hook mode: what runs each time Claude Code fires one of PerchWin's hooks.
//!
//! Reads the hook's JSON from stdin, hands it to the running PerchWin over its pipe, and prints the answer, if any.
//! When PerchWin is not running it says nothing and exits at once, so Claude Code goes on as if the hook were not there.

use perchwin_core::server::read_answer;
use perchwin_core::wire::Request;
use std::io::{Read, Write};
use tokio::io::AsyncWriteExt;

pub fn run(args: &[String]) -> i32 {
    let [agent, event, ..] = args else { return 0 };
    let mut body = String::new();
    let _ = std::io::stdin().read_to_string(&mut body);
    let req = Request {
        agent: agent.clone(),
        event: event.clone(),
        pid: None,
        entrypoint: std::env::var("CLAUDE_CODE_ENTRYPOINT").ok(),
        body,
    };
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return 0 };
    let answer = rt.block_on(send(req));
    if !answer.is_empty() {
        let mut out = std::io::stdout();
        let _ = out.write_all(&answer);
        let _ = out.write_all(b"\n");
        let _ = out.flush();
    }
    0
}

pub fn user() -> String {
    std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_else(|_| "me".into())
}

#[cfg(windows)]
async fn send(req: Request) -> Vec<u8> {
    use std::time::Duration;
    use tokio::net::windows::named_pipe::ClientOptions;
    const ERROR_FILE_NOT_FOUND: i32 = 2;
    const ERROR_PIPE_BUSY: i32 = 231;
    let name = perchwin_core::wire::pipe_name(&user());
    let (mut busy, mut missing) = (0, 0);
    let mut pipe = loop {
        match ClientOptions::new().open(&name) {
            Ok(p) => break p,
            // Every instance is serving another hook: wait a moment.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && busy < 100 => busy += 1,
            // Between two connections the pipe is briefly gone; for longer, PerchWin is not running.
            Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND) && missing < 3 => missing += 1,
            Err(_) => return vec![],
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    if pipe.write_all(&req.to_line()).await.is_err() {
        return vec![];
    }
    read_answer(&mut pipe).await
}

#[cfg(unix)]
async fn send(req: Request) -> Vec<u8> {
    // For working on PerchWin from a Mac or Linux: the same talk over a Unix socket.
    let Ok(mut s) = tokio::net::UnixStream::connect(crate::gui::socket_path()).await else { return vec![] };
    if s.write_all(&req.to_line()).await.is_err() {
        return vec![];
    }
    read_answer(&mut s).await
}
