// SPDX-License-Identifier: GPL-3.0-only
//! wimp-agent: runs programs on the user's computer for wimp
//! applications in the browser (see `wimp::program`). It listens on the
//! loopback interface, talks to the pages its configuration names if
//! they have its key, and runs the programs listed there. It opens no
//! connections, and keeps nothing of what passes through.

pub mod config;
pub mod sandbox;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::sync::{Notify, Semaphore};
use wimp::program::{AgentKey, Event, LARGEST_FILE, NONCE_LEN, Request, Running, Welcome, proven};

use config::Config;

/// Programs, and pages introducing themselves, at once.
const AT_ONCE: usize = 16;
/// How long a page has to say what it wants.
const PATIENCE: Duration = Duration::from_secs(10);
/// A request with one file of the largest size, and some room.
const LARGEST_MESSAGE: usize = LARGEST_FILE + (1 << 20);
/// Close code for whoever is turned away.
pub const REFUSED: u16 = 4403;

/// The agent's state.
pub struct Agent {
    config: Config,
    key: AgentKey,
    places: Semaphore,
}

/// The agent's one route.
pub fn router(config: Config, key: AgentKey) -> Router {
    let agent = Agent {
        config,
        key,
        places: Semaphore::new(AT_ONCE),
    };
    Router::new()
        .route("/", get(connect))
        .with_state(Arc::new(agent))
}

/// Browsers say which page a WebSocket is for, and pages cannot lie
/// about it.
async fn connect(
    State(agent): State<Arc<Agent>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let origin = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    let Some(page) = origin.filter(|o| agent.config.trusts(o)) else {
        eprintln!("wimp-agent: turned away {}", origin.unwrap_or("no page"));
        return StatusCode::FORBIDDEN.into_response();
    };
    let page = page.to_owned();
    upgrade
        .max_message_size(LARGEST_MESSAGE)
        .max_frame_size(LARGEST_MESSAGE)
        .on_upgrade(move |mut socket| async move {
            if let Err(why) = serve(&agent, &mut socket, &page).await {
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
async fn serve(agent: &Agent, socket: &mut WebSocket, page: &str) -> Result<(), String> {
    let _place = agent
        .places
        .try_acquire()
        .map_err(|_| "wimp-agent is busy")?;
    introduce(agent, socket).await?;
    let Some(request) = next(socket).await else {
        return Ok(());
    };
    let request = Request::decode(&request).ok_or("wimp-agent is of another version")?;
    eprintln!(
        "wimp-agent: {} {} for {page}",
        request.name,
        request.args.join(" ")
    );
    let news = Arc::new(Notify::new());
    let teller = Arc::clone(&news);
    let running = agent
        .config
        .allow(request)?
        .start_with(move || teller.notify_one())
        .map_err(|e| e.to_string())?;
    pass_on(socket, running, &news).await;
    Ok(())
}

/// Both sides show that they have the key.
async fn introduce(agent: &Agent, socket: &mut WebSocket) -> Result<(), String> {
    const STRANGER: &str = "this page does not have wimp-agent's key: wimp-agent --key shows it";
    let mut nonce = [0; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|e| e.to_string())?;
    send(socket, nonce.to_vec()).await;
    let answer = tokio::time::timeout(PATIENCE, next(socket)).await;
    let page = answer
        .ok()
        .flatten()
        .and_then(|answer| proven(&agent.key, &nonce, &answer))
        .ok_or(STRANGER)?;
    let welcome = Welcome {
        programs: agent.config.programs(),
    };
    send(socket, welcome.encode(&agent.key, &nonce, &page)).await;
    Ok(())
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
