// SPDX-License-Identifier: GPL-3.0-only
//! Programs through `wimp-agent` on the user's computer: a WebSocket to
//! the loopback interface per program (see [`super::protocol`]). The
//! browser asks the user once whether the page may reach it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::rc::Rc;

use js_sys::{ArrayBuffer, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};

use super::{AGENT, AgentKey, Event, NONCE_LEN, Program, Request, Welcome, answer};
use crate::share::Guest;
use crate::store;

/// Where the agent's key is kept, in this browser only.
const KEY_FILE: &str = "/home/.config/wimp/agent-key";
const NO_AGENT: &str = "no programs here yet: run wimp-agent on this computer \
                        and paste its key under Programs, above the windows";
const NO_ANSWER: &str = "wimp-agent does not answer: does it run, and may this \
                         page reach programs on this computer?";
const STRANGER: &str = "what answers there is not the wimp-agent this key is from";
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
    let key = kept_key().ok_or_else(|| io::Error::new(ErrorKind::NotFound, NO_AGENT))?;
    let events = Rc::new(RefCell::new(VecDeque::new()));
    let queue = Rc::clone(&events);
    let mut request = Some(Request::from(program));
    let mut ended = false;
    let line = Line::open(key, move |socket, heard| {
        let event = match heard {
            Heard::Welcome(_) => {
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

thread_local! {
    /// The introduction under way for the Programs form.
    static MEETING: RefCell<Option<Line>> = const { RefCell::new(None) };
}

/// Keeps `key` and tries it: `met` gets the names of the programs the
/// agent runs, or why there are none.
pub fn meet_agent(key: &str, met: impl Fn(Result<Vec<String>, String>) + 'static) {
    let met = Rc::new(met);
    let told = Rc::clone(&met);
    match call_agent(key, move |result| told(result)) {
        Ok(line) => MEETING.set(Some(line)),
        Err(e) => met(Err(e.to_string())),
    }
}

fn call_agent(key: &str, met: impl Fn(Result<Vec<String>, String>) + 'static) -> io::Result<Line> {
    let key = AgentKey::parse(key)
        .ok_or_else(|| io::Error::other("that is no key: wimp-agent --key shows it"))?;
    store::write(KEY_FILE, key.to_text())?;
    Line::open(key, move |_, heard| match heard {
        Heard::Welcome(welcome) => met(Ok(welcome.programs)),
        Heard::Closed(why) => met(Err(why)),
        Heard::Message(_) => {}
    })
}

/// Forgets the agent's key; this browser runs no more programs.
pub fn forget_agent() -> io::Result<()> {
    MEETING.set(None);
    match store::remove_file(KEY_FILE) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn kept_key() -> Option<AgentKey> {
    AgentKey::parse(&store::read_to_string(KEY_FILE).ok()?)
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
    /// The agent is the one the key is from, and believes this page.
    Welcome(Welcome),
    Message(Vec<u8>),
    /// It hung up, and why.
    Closed(String),
}

/// How far the introduction is.
enum Stage {
    Greeting,
    Answered {
        agent: [u8; NONCE_LEN],
        page: [u8; NONCE_LEN],
    },
    Talking,
}

/// A connection to the agent; dropping it hangs up.
struct Line {
    socket: WebSocket,
    _handlers: (
        Closure<dyn FnMut(MessageEvent)>,
        Closure<dyn FnMut(CloseEvent)>,
    ),
}

impl Line {
    fn open(key: AgentKey, heard: impl FnMut(&WebSocket, Heard) + 'static) -> io::Result<Line> {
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
            match listen(&mut stage, &key, &other, bytes) {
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
            _handlers: (on_message, on_close),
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
    key: &AgentKey,
    socket: &WebSocket,
    bytes: Vec<u8>,
) -> Result<Option<Heard>, String> {
    match stage {
        Stage::Greeting => {
            let agent = bytes.try_into().map_err(|_| STRANGER)?;
            let page = crate::random::bytes();
            socket
                .send_with_u8_array(&answer(key, &agent, &page))
                .map_err(text)?;
            *stage = Stage::Answered { agent, page };
            Ok(None)
        }
        Stage::Answered { agent, page } => {
            let welcome = Welcome::decode(&bytes, key, agent, page).ok_or(STRANGER)?;
            *stage = Stage::Talking;
            Ok(Some(Heard::Welcome(welcome)))
        }
        Stage::Talking => Ok(Some(Heard::Message(bytes))),
    }
}
