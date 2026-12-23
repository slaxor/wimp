// SPDX-License-Identifier: GPL-3.0-only
//! Programs through `wimp-agent` on the user's computer: a WebSocket to
//! the loopback interface per program (see [`super::protocol`]). The
//! first time the user is asked twice: by the browser, whether the page
//! may reach this computer's programs, and by the agent, whether it may
//! run this one.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::rc::Rc;

use js_sys::{ArrayBuffer, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};

use super::{AGENT, AgentKey, Event, Hello, NONCE_LEN, Program, Request, welcome};
use crate::share::Guest;
use crate::store;

/// The keys for what the user allowed this page, in this browser only:
/// a line `<program> <key>` each.
const KEYS_FILE: &str = "/home/.config/wimp/agent-keys";
const NO_ANSWER: &str = "wimp-agent does not answer: see Programs, above the windows";
const STRANGER: &str = "what answers there is not the wimp-agent you allowed this: \
                        see Forget under Programs, above the windows";
const GUEST: &str = "only the session's host can run programs";

pub struct Running {
    events: Rc<RefCell<VecDeque<Event>>>,
    _line: Line,
}

impl Running {
    pub fn events(&self) -> Vec<Event> {
        self.events.borrow_mut().drain(..).collect()
    }
}

pub fn start(program: Program, wake: impl Fn() + 'static) -> io::Result<Running> {
    if is_guest() {
        return Err(io::Error::new(ErrorKind::PermissionDenied, GUEST));
    }
    let name = program.name.clone();
    let events = Rc::new(RefCell::new(VecDeque::new()));
    let queue = Rc::clone(&events);
    let mut request = Some(Request::from(program));
    let mut ended = false;
    let line = Line::open(name, move |socket, heard| {
        let event = match heard {
            Heard::Welcome => {
                let sent = request
                    .take()
                    .map(|r| socket.send_with_u8_array(&r.encode()));
                match sent {
                    Some(Err(e)) => Event::Ended(Err(text(e))),
                    _ => return,
                }
            }
            Heard::Message(bytes) => Event::decode(&bytes)
                .unwrap_or_else(|| Event::Ended(Err("wimp-agent is of another version".into()))),
            Heard::Closed(why) => Event::Ended(Err(why)),
        };
        if ended {
            return;
        }
        ended = matches!(event, Event::Ended(_));
        queue.borrow_mut().push_back(event);
        wake();
    })?;
    Ok(Running {
        events,
        _line: line,
    })
}

/// Forgets what the user allowed this page: they are asked again.
pub fn forget_agent() -> io::Result<()> {
    match store::remove_file(KEYS_FILE) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn kept_keys() -> String {
    store::read_to_string(KEYS_FILE).unwrap_or_default()
}

fn kept_key(program: &str) -> Option<AgentKey> {
    kept_keys()
        .lines()
        .filter_map(|line| line.rsplit_once(' '))
        .find(|(name, _)| *name == program)
        .and_then(|(_, key)| AgentKey::parse(key))
}

fn keep_key(program: &str, key: &AgentKey) -> io::Result<()> {
    let keys = kept_keys();
    store::write(KEYS_FILE, format!("{keys}{program} {}\n", key.to_text()))
}

/// On a shared session's page the windows are someone else's; what they
/// hold must not reach this computer's programs.
pub fn is_guest() -> bool {
    let Some(location) = web_sys::window().map(|w| w.location()) else {
        return false;
    };
    match (location.pathname(), location.hash()) {
        (Ok(path), Ok(hash)) => Guest::from_location(&path, &hash).is_some(),
        _ => false,
    }
}

fn complain(message: &str) {
    web_sys::console::error_1(&message.into());
}

fn text(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

/// What a [`Line`] brings.
enum Heard {
    /// The page may run the program.
    Welcome,
    Message(Vec<u8>),
    /// It hung up, and why.
    Closed(String),
}

/// How far the introduction is.
enum Stage {
    Greeting,
    /// The agent asks the user, and will send a key.
    Asking,
    /// This is what an agent with the key says.
    Expecting(Vec<u8>),
    Talking,
}

/// A connection to the agent; dropping it hangs up.
struct Line {
    socket: WebSocket,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_close: Closure<dyn FnMut(CloseEvent)>,
}

impl Line {
    fn open(program: String, heard: impl FnMut(&WebSocket, Heard) + 'static) -> io::Result<Line> {
        let socket =
            WebSocket::new(&format!("ws://{AGENT}")).map_err(|e| io::Error::other(text(e)))?;
        socket.set_binary_type(BinaryType::Arraybuffer);
        let heard = Rc::new(RefCell::new(heard));

        let (other, tell) = (socket.clone(), Rc::clone(&heard));
        let mut stage = Stage::Greeting;
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            let Ok(buffer) = event.data().dyn_into::<ArrayBuffer>() else {
                return;
            };
            let bytes = Uint8Array::new(&buffer).to_vec();
            match listen(&mut stage, &program, &other, bytes) {
                Ok(None) => {}
                Ok(Some(news)) => tell.borrow_mut()(&other, news),
                Err(why) => {
                    tell.borrow_mut()(&other, Heard::Closed(why));
                    let _ = other.close();
                }
            }
        });
        let ended = socket.clone();
        let on_close = Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
            let why = match event.reason() {
                reason if reason.is_empty() => NO_ANSWER.into(),
                reason => reason,
            };
            heard.borrow_mut()(&ended, Heard::Closed(why));
        });
        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        Ok(Line {
            socket,
            _on_message: on_message,
            _on_close: on_close,
        })
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        if let Err(e) = self.socket.close() {
            complain(&text(e));
        }
    }
}

/// Takes the introduction a step further; afterwards passes on what
/// comes. An error ends the connection.
fn listen(
    stage: &mut Stage,
    program: &str,
    socket: &WebSocket,
    bytes: Vec<u8>,
) -> Result<Option<Heard>, String> {
    match stage {
        Stage::Greeting => {
            let agent: [u8; NONCE_LEN] = bytes.try_into().map_err(|_| STRANGER)?;
            let hello;
            (hello, *stage) = match kept_key(program) {
                Some(key) => {
                    let page = crate::random::bytes();
                    let expected = welcome(&key, &agent, &page);
                    let hello = Hello::known(program, &key, &agent, &page);
                    (hello, Stage::Expecting(expected))
                }
                None => (Hello::stranger(program), Stage::Asking),
            };
            socket.send_with_u8_array(&hello.encode()).map_err(text)?;
            return Ok(None);
        }
        Stage::Asking => {
            let key = AgentKey::new(bytes.try_into().map_err(|_| STRANGER)?);
            keep_key(program, &key).map_err(|e| e.to_string())?;
        }
        Stage::Expecting(expected) if *expected == bytes => {}
        Stage::Expecting(_) => return Err(STRANGER.into()),
        Stage::Talking => return Ok(Some(Heard::Message(bytes))),
    }
    *stage = Stage::Talking;
    Ok(Some(Heard::Welcome))
}
