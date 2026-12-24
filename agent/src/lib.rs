// SPDX-License-Identifier: GPL-3.0-only
//! wimp-agent: runs programs on the user's computer for wimp
//! applications in the browser (see `wimp::program`). It listens on the
//! loopback interface and runs programs it has rules for ([`config`]),
//! each page's first one only after asking the user in a window. It
//! opens no connections, and keeps nothing of what passes through but
//! what the user allowed ([`allowed`]).

pub mod allowed;
pub mod config;
pub mod install;
pub mod sandbox;
pub mod window;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::process::Command;
use tokio::sync::{Notify, Semaphore};
use wimp::program::{AgentKey, Event, Hello, LARGEST_FILE, NONCE_LEN, Request, Running, welcome};

use allowed::Allowed;
use config::Config;

/// Programs, and pages introducing themselves, at once.
const AT_ONCE: usize = 16;
/// How long a page has to say what it wants.
const PATIENCE: Duration = Duration::from_secs(10);
/// A request with one file of the largest size, and some room.
const LARGEST_MESSAGE: usize = LARGEST_FILE + (1 << 20);
/// Close code for whoever is turned away.
pub const REFUSED: u16 = 4403;

/// What the program that asks the user ends with. Anything but these is
/// a failure to ask.
pub const YES: i32 = 0;
pub const NO: i32 = 3;
/// A page the user turned down this often in a row asks no more until
/// the agent starts again.
const ENOUGH: u32 = 3;

/// The agent's state.
pub struct Agent {
    /// Reads the rules, for every request: changes count at once.
    pub rules: Box<dyn Fn() -> Result<Config, String> + Send + Sync>,
    /// The agent's own secret.
    pub key: AgentKey,
    /// What the user allowed.
    pub allowed: Allowed,
    /// The words that run the program asking the user; the question
    /// follows.
    pub ask: Vec<String>,
}

struct Shared {
    agent: Agent,
    places: Semaphore,
    asking: Semaphore,
    refused: Mutex<HashMap<String, u32>>,
}

/// The agent's one route.
pub fn router(agent: Agent) -> Router {
    let shared = Shared {
        agent,
        places: Semaphore::new(AT_ONCE),
        asking: Semaphore::new(1),
        refused: Mutex::default(),
    };
    Router::new()
        .route("/", get(connect))
        .with_state(Arc::new(shared))
}

/// Browsers say which page a WebSocket is for, and pages cannot lie
/// about it.
async fn connect(
    State(shared): State<Arc<Shared>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let origin = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    let Some(page) = origin.filter(|o| is_safe_page(o)) else {
        eprintln!("wimp-agent: turned away {}", origin.unwrap_or("no page"));
        return StatusCode::FORBIDDEN.into_response();
    };
    let page = page.to_owned();
    upgrade
        .max_message_size(LARGEST_MESSAGE)
        .max_frame_size(LARGEST_MESSAGE)
        .on_upgrade(move |mut socket| async move {
            if let Err(why) = serve(&shared, &mut socket, &page).await {
                eprintln!("wimp-agent: {page}: {why}");
                let reason = shortened(&why);
                let close = CloseFrame {
                    code: REFUSED,
                    reason: reason.into(),
                };
                // A page that is gone needs no telling.
                socket.send(Message::Close(Some(close))).await.ok();
            }
        })
}

/// Whether nobody on the way can have changed the page: it came
/// encrypted, or from this computer. The user has to be able to read
/// its name, too.
fn is_safe_page(origin: &str) -> bool {
    const LONGEST: usize = 200;
    let local = |rest: &str| {
        let host = rest.rsplit_once(':').map_or(rest, |(host, _)| host);
        matches!(host, "localhost" | "127.0.0.1")
    };
    let safe = match origin.split_once("://") {
        Some(("https", host)) => !host.is_empty(),
        Some(("http", host)) => local(host),
        _ => false,
    };
    safe && origin.len() <= LONGEST && !origin.contains(char::is_whitespace)
}

/// A close frame holds 123 bytes of reason.
fn shortened(why: &str) -> String {
    let mut end = why.len().min(120);
    while !why.is_char_boundary(end) {
        end -= 1;
    }
    why[..end].into()
}

/// One connection from introduction to the program's end. An error is
/// what to tell the page.
async fn serve(shared: &Shared, socket: &mut WebSocket, page: &str) -> Result<(), String> {
    let _place = shared
        .places
        .try_acquire()
        .map_err(|_| "wimp-agent is busy")?;
    let config = (shared.agent.rules)()?;
    let Some(program) = introduce(shared, &config, socket, page).await? else {
        return Ok(());
    };
    let Some(request) = next(socket).await else {
        return Ok(());
    };
    let request = Request::decode(&request)
        .filter(|request| request.name == program)
        .ok_or(OTHER_VERSION)?;
    eprintln!("wimp-agent: {page}: {program} {}", request.args.join(" "));
    let news = Arc::new(Notify::new());
    let teller = Arc::clone(&news);
    let running = config
        .allow(request)?
        .start_with(move || teller.notify_one())
        .map_err(|e| e.to_string())?;
    pass_on(socket, running, &news).await;
    Ok(())
}

const OTHER_VERSION: &str = "wimp-agent is of another version";

/// The program the page may run: the user allowed it, now or before, and
/// both sides have the key for it. None when the page is gone.
async fn introduce(
    shared: &Shared,
    config: &Config,
    socket: &mut WebSocket,
    page: &str,
) -> Result<Option<String>, String> {
    let agent = &shared.agent;
    let mut nonce = [0; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|e| e.to_string())?;
    send(socket, nonce.to_vec()).await;
    let hello = tokio::time::timeout(PATIENCE, next(socket)).await;
    let Some(hello) = hello.map_err(|_| "the page did not say what it wants")? else {
        return Ok(None);
    };
    let hello = Hello::decode(&hello).ok_or(OTHER_VERSION)?;
    let program = &hello.program;
    let key = agent.key.of_page(page, program);
    let proven = hello.proven(&key, &nonce);
    if proven.is_none() && !hello.is_stranger() {
        return Err("allowed by another wimp-agent: see Forget under Programs".into());
    }
    let allowed = proven.is_some() && agent.allowed.has(page, program).map_err(no_file)?;
    if !allowed {
        let question = config.question(page, program)?;
        tokio::select! {
            answer = ask(shared, page, &question) => answer?,
            // It says nothing while it waits: this is it leaving.
            _ = next(socket) => return Ok(None),
        }
        agent.allowed.add(page, program).map_err(no_file)?;
        eprintln!("wimp-agent: {page}: may run {program} from now on");
    }
    let answer = match proven {
        Some(page) => welcome(&key, &nonce, &page),
        None => key.to_bytes().to_vec(),
    };
    send(socket, answer).await;
    Ok(Some(hello.program))
}

fn no_file(e: std::io::Error) -> String {
    format!("wimp-agent's list of what you allowed: {e}")
}

/// Asks the user, one question at a time; an error unless they agree.
async fn ask(shared: &Shared, page: &str, question: &str) -> Result<(), String> {
    let refused = || {
        shared
            .refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    };
    if refused().get(page).is_some_and(|&times| times >= ENOUGH) {
        return Err(
            "you turned this page down before: restart wimp-agent to be asked again".into(),
        );
    }
    let _alone = shared
        .asking
        .try_acquire()
        .map_err(|_| "wimp-agent has another question open: answer that first")?;
    // Counted until answered: a page that leaves and comes back would
    // open one window after the other.
    *refused().entry(page.into()).or_default() += 1;
    let (program, args) = shared
        .agent
        .ask
        .split_first()
        .ok_or("nothing to ask with")?;
    let answer = Command::new(program)
        .args(args)
        .arg(question)
        .kill_on_drop(true)
        .status()
        .await
        .map_err(|e| format!("wimp-agent could not ask you: {e}"))?;
    match answer.code() {
        Some(YES) => {
            refused().remove(page);
            Ok(())
        }
        Some(NO) => Err("you did not allow it".into()),
        _ => Err("wimp-agent could not open its window to ask you".into()),
    }
}

/// The program's events to the page, until it ends or the page hangs up,
/// which stops it.
async fn pass_on(socket: &mut WebSocket, running: Running, news: &Notify) {
    loop {
        tokio::select! {
            () = news.notified() => {
                for event in running.events() {
                    let last = matches!(event, Event::Ended(_));
                    if !send(socket, event.encode()).await || last {
                        return;
                    }
                }
            }
            heard = next(socket) => if heard.is_none() {
                return;
            }
        }
    }
}

/// The next binary message; None when the page is gone.
async fn next(socket: &mut WebSocket) -> Option<Vec<u8>> {
    loop {
        match socket.recv().await? {
            Ok(Message::Binary(bytes)) => return Some(bytes.to_vec()),
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

/// False when the page is gone.
async fn send(socket: &mut WebSocket, bytes: Vec<u8>) -> bool {
    socket.send(Message::Binary(bytes.into())).await.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_come_encrypted_or_from_here() {
        let long = format!("https://{}.example", "a".repeat(200));
        let cases = [
            ("https://desk.example.org", true),
            ("https://desk.example.org:8443", true),
            ("http://localhost:8080", true),
            ("http://127.0.0.1:8000", true),
            ("http://desk.example.org", false),
            ("http://localhost.example.org", false),
            (long.as_str(), false),
            ("https://", false),
            ("null", false),
            ("", false),
        ];
        for (origin, want) in cases {
            assert_eq!(is_safe_page(origin), want, "{origin:?}");
        }
    }
}
