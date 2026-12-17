// SPDX-License-Identifier: GPL-3.0-only
//! The relay of shared wimp sessions (see `wimp::share`). A session's
//! host connects to `/relay/<id>/<app>?host` and sends the secret whose
//! hash is the id; guests connect to `/relay/<id>/<app>`. Guests' frames
//! go to the host with the guest's number in front, the host's go to the
//! guest whose number is in front, or to all for 0. The host hears
//! `joined <n>` and `left <n>` as text.
//!
//! Everything passing through is sealed with a key the relay never
//! sees. Nothing is written anywhere, ids are not logged, and a session
//! ends with its host: the guests are let go.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as UrlPath, RawQuery, State};
use axum::response::Response;
use axum::routing::get;
use tokio::sync::mpsc::{self, Receiver, Sender};
use tower_http::services::{ServeDir, ServeFile};

/// How long a host has to show its secret.
const PROOF_TIME: Duration = Duration::from_secs(10);
/// How often quiet connections are pinged, so that proxies in between
/// do not take them for idle.
const PING_EVERY: Duration = Duration::from_secs(30);
/// Close code for a session that has no host (yet, or any more).
pub const NO_SESSION: u16 = 4404;
/// Close code for a host that could not prove the id.
pub const NOT_HOST: u16 = 4403;
/// Close code for a full relay or session.
pub const FULL: u16 = 4429;

/// What the relay allows.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Sessions at once, over all hosts.
    pub sessions: usize,
    /// Guests in one session.
    pub guests: usize,
    /// Bytes in one message.
    pub message: usize,
    /// Messages waiting for one slow connection before it is let go.
    pub backlog: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            sessions: 256,
            guests: 16,
            message: 16 << 20,
            backlog: 64,
        }
    }
}

/// One session: its host and guests, as channels to their sockets.
struct Session {
    /// Tells this session from a later one under the same name.
    generation: u64,
    host: Sender<Message>,
    guests: HashMap<u32, Sender<Message>>,
    last_guest: u32,
}

#[derive(Default)]
struct Sessions {
    by_name: HashMap<String, Session>,
    generations: u64,
}

#[derive(Clone)]
struct Relay {
    sessions: Arc<Mutex<Sessions>>,
    limits: Limits,
}

impl Relay {
    fn sessions(&self) -> MutexGuard<'_, Sessions> {
        self.sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The relay's routes; with `site`, also the files there, any other
/// path answered with its `index.html` (for trying it out without a web
/// server in front).
pub fn router(limits: Limits, site: Option<&Path>) -> Router {
    let relay = Relay {
        sessions: Arc::default(),
        limits,
    };
    let router = Router::new()
        .route("/relay/{id}/{app}", get(connect))
        .route("/healthz", get(|| async { "ok" }))
        .with_state(relay);
    match site {
        Some(dir) => router
            .fallback_service(ServeDir::new(dir).fallback(ServeFile::new(dir.join("index.html")))),
        None => router,
    }
}

async fn connect(
    State(relay): State<Relay>,
    UrlPath((id, app)): UrlPath<(String, String)>,
    RawQuery(query): RawQuery,
    upgrade: WebSocketUpgrade,
) -> Response {
    let hosting = query.as_deref() == Some("host");
    let upgrade = upgrade.max_message_size(relay.limits.message);
    upgrade.on_upgrade(move |socket| async move {
        if !wimp::share::is_id(&id) || !is_app(&app) {
            return refuse(socket, NO_SESSION, "no such session").await;
        }
        let name = format!("{id}/{app}");
        if hosting {
            host(relay, socket, id, name).await;
        } else {
            guest(relay, socket, name).await;
        }
    })
}

fn is_app(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Closes with `code` and `reason`; a client that is gone already needs
/// no telling.
async fn refuse(mut socket: WebSocket, code: u16, reason: &'static str) {
    let close = Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }));
    socket.send(close).await.ok();
}

async fn host(relay: Relay, mut socket: WebSocket, id: String, name: String) {
    let proof = tokio::time::timeout(PROOF_TIME, socket.recv()).await;
    let proven = matches!(&proof, Ok(Some(Ok(Message::Text(p)))) if wimp::share::proves(&id, p));
    if !proven {
        return refuse(socket, NOT_HOST, "not the host").await;
    }
    let (tx, rx) = mpsc::channel(relay.limits.backlog);
    let Some(generation) = open(&relay, &name, tx) else {
        return refuse(socket, FULL, "relay full").await;
    };
    run_host(&relay, &mut socket, &name, rx).await;
    close(&relay, &name, generation);
}

/// Opens session `name` for a host; a host already there is let go
/// with its guests (it reloaded, say). None when the relay is full.
fn open(relay: &Relay, name: &str, host: Sender<Message>) -> Option<u64> {
    let mut sessions = relay.sessions();
    if !sessions.by_name.contains_key(name) && sessions.by_name.len() >= relay.limits.sessions {
        return None;
    }
    sessions.generations += 1;
    let generation = sessions.generations;
    let session = Session {
        generation,
        host,
        guests: HashMap::new(),
        last_guest: 0,
    };
    if let Some(old) = sessions.by_name.insert(name.to_owned(), session) {
        let _ = old.host.try_send(Message::Close(None));
        old.guests.values().for_each(let_go);
    }
    Some(generation)
}

fn close(relay: &Relay, name: &str, generation: u64) {
    let mut sessions = relay.sessions();
    if sessions
        .by_name
        .get(name)
        .is_some_and(|s| s.generation == generation)
        && let Some(session) = sessions.by_name.remove(name)
    {
        session.guests.values().for_each(let_go);
    }
}

fn let_go(guest: &Sender<Message>) {
    let close = Message::Close(Some(CloseFrame {
        code: NO_SESSION,
        reason: "the host left".into(),
    }));
    let _ = guest.try_send(close);
}

async fn run_host(relay: &Relay, socket: &mut WebSocket, name: &str, mut rx: Receiver<Message>) {
    let mut ping = pinger();
    loop {
        tokio::select! {
            _ = ping.tick() => if !pass_on(socket, Message::Ping(Default::default())).await {
                return;
            },
            received = socket.recv() => match received {
                Some(Ok(Message::Binary(frame))) => to_guests(relay, name, &frame),
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
            sent = rx.recv() => {
                let Some(message) = sent else { return };
                if !pass_on(socket, message).await {
                    return;
                }
            }
        }
    }
}

/// Ticks every [`PING_EVERY`], the first time after one.
fn pinger() -> tokio::time::Interval {
    tokio::time::interval_at(tokio::time::Instant::now() + PING_EVERY, PING_EVERY)
}

/// Sends `message` on; false when the connection is done: the socket
/// failed or the message closed it.
async fn pass_on(socket: &mut WebSocket, message: Message) -> bool {
    let closing = matches!(message, Message::Close(_));
    socket.send(message).await.is_ok() && !closing
}

/// A host's frame to the guest it names, or to all of them for 0. A
/// guest that cannot keep up is let go.
fn to_guests(relay: &Relay, name: &str, frame: &[u8]) {
    let Some((peer, sealed)) = wimp::share::unframe(frame) else {
        return;
    };
    let mut sessions = relay.sessions();
    let Some(session) = sessions.by_name.get_mut(name) else {
        return;
    };
    let message = Message::Binary(sealed.to_vec().into());
    session.guests.retain(|&number, guest| {
        (peer != 0 && number != peer) || guest.try_send(message.clone()).is_ok()
    });
}

async fn guest(relay: Relay, mut socket: WebSocket, name: String) {
    let (tx, rx) = mpsc::channel(relay.limits.backlog);
    let joined = {
        let mut sessions = relay.sessions();
        let limit = relay.limits.guests;
        sessions.by_name.get_mut(&name).map(|session| {
            if session.guests.len() >= limit {
                return None;
            }
            session.last_guest += 1;
            let number = session.last_guest;
            session.guests.insert(number, tx);
            let _ = session
                .host
                .try_send(Message::Text(format!("joined {number}").into()));
            Some((number, session.generation, session.host.clone()))
        })
    };
    let (number, generation, host) = match joined {
        None => return refuse(socket, NO_SESSION, "no such session").await,
        Some(None) => return refuse(socket, FULL, "session full").await,
        Some(Some(joined)) => joined,
    };
    run_guest(&mut socket, number, &host, rx).await;
    let mut sessions = relay.sessions();
    if let Some(session) = sessions.by_name.get_mut(&name)
        && session.generation == generation
        && session.guests.remove(&number).is_some()
    {
        let _ = session
            .host
            .try_send(Message::Text(format!("left {number}").into()));
    }
}

async fn run_guest(
    socket: &mut WebSocket,
    number: u32,
    host: &Sender<Message>,
    mut rx: Receiver<Message>,
) {
    let mut ping = pinger();
    loop {
        tokio::select! {
            _ = ping.tick() => if !pass_on(socket, Message::Ping(Default::default())).await {
                return;
            },
            received = socket.recv() => match received {
                Some(Ok(Message::Binary(sealed))) => {
                    let frame = wimp::share::frame(number, &sealed);
                    if host.try_send(Message::Binary(frame.into())).is_err() {
                        return;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
            sent = rx.recv() => {
                let Some(message) = sent else { return };
                if !pass_on(socket, message).await {
                    return;
                }
            }
        }
    }
}
