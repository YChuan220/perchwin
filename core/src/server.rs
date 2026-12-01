//! One hook connection, from its request to its answer. The stream is a Windows named pipe in the app, and an in-memory
//! pipe in the tests: anything that reads and writes.
//!
//! The answer goes back with its length first (`<bytes>\n<body>`), and the server waits for the hook to hang up before it
//! lets go of the pipe: on Windows, closing a pipe's server end can drop bytes the client has not read yet.

use crate::hub::{Decision, Hub};
use crate::wire::read_request;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// How long a hook may take to send its request, and to hang up after its answer.
const TIMEOUT: Duration = Duration::from_secs(5);

/// Serves one connection. `changed` runs whenever the card should be drawn again.
pub async fn serve<S>(stream: S, hub: Arc<Mutex<Hub>>, changed: Arc<dyn Fn() + Send + Sync>)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (r, mut w) = tokio::io::split(stream);
    let mut reader = BufReader::new(r);
    let Ok(Some(req)) = tokio::time::timeout(TIMEOUT, read_request(&mut reader)).await else {
        return;
    };
    let decision = hub.lock().unwrap().on_request(&req, crate::now_ms());
    changed();
    match decision {
        Decision::Respond(body) => respond(&mut w, &mut reader, &body).await,
        Decision::Hold { ask_id, answer } => {
            // The hook sends nothing more. A read that ends means it went away: the app answered, or the session ended.
            let mut probe = [0u8; 1];
            let answered = tokio::select! {
                got = answer => Some(got.unwrap_or_default()),   // an error: the request was let go, no decision
                _ = reader.read(&mut probe) => None,
            };
            match answered {
                Some(body) => respond(&mut w, &mut reader, &body).await,
                None => {
                    hub.lock().unwrap().abandon(&ask_id, crate::now_ms());
                    changed();
                }
            }
        }
    }
}

async fn respond<W, R>(w: &mut W, r: &mut R, body: &[u8])
where
    W: AsyncWrite + Unpin,
    R: AsyncBufRead + Unpin,
{
    let mut out = format!("{}\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    if w.write_all(&out).await.is_err() || w.flush().await.is_err() {
        return;
    }
    let mut probe = [0u8; 1];
    let _ = tokio::time::timeout(TIMEOUT, r.read(&mut probe)).await;
}

/// The hook's side: reads an answer written by `respond`. Empty when there is none.
pub async fn read_answer<R: AsyncRead + Unpin>(r: R) -> Vec<u8> {
    let mut r = BufReader::new(r);
    let mut len = Vec::new();
    loop {
        let mut b = [0u8; 1];
        match r.read(&mut b).await {
            Ok(1) if b[0] == b'\n' => break,
            Ok(1) if len.len() < 12 => len.push(b[0]),
            _ => return vec![],
        }
    }
    let Some(n) = std::str::from_utf8(&len).ok().and_then(|s| s.parse::<usize>().ok()) else { return vec![] };
    let mut body = vec![0u8; n];
    if r.read_exact(&mut body).await.is_err() {
        return vec![];
    }
    body
}
