// SPDX-License-Identifier: GPL-3.0-only
//! What the page and `wimp-agent` say to each other: one WebSocket per
//! program, binary messages.
//!
//! 1. The agent sends a nonce.
//! 2. The page sends a nonce of its own and an [`answer`] to both.
//! 3. The agent sends its answer and the names of its programs
//!    ([`Welcome`]).
//! 4. The page sends a [`Request`].
//! 5. The agent sends [`Event`]s, the last one [`Event::Ended`].
//!
//! Both show with their answers that they have the [`AgentKey`], which
//! itself never travels: a page without it runs nothing, and another
//! program listening on the agent's port gets no data. A page that hangs
//! up stops its program.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

use super::{Event, File, Program};
use crate::wire::{Reader, put_bytes, put_len, put_str, put_strs};

/// Bytes in a nonce.
pub const NONCE_LEN: usize = 32;
const KEY_LEN: usize = 32;
const PROOF_LEN: usize = 32;

const OUT: u8 = b'O';
const ERR: u8 = b'E';
const OUTPUT: u8 = b'F';
const DONE: u8 = b'D';
const FAILED: u8 = b'X';

/// The secret page and agent share: the agent makes it, the user pastes
/// it into the page.
#[derive(Clone, PartialEq, Eq)]
pub struct AgentKey([u8; KEY_LEN]);

/// Not the key itself: it would end up in logs.
impl std::fmt::Debug for AgentKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AgentKey(..)")
    }
}

impl AgentKey {
    /// A key from random bytes.
    pub fn new(random: [u8; KEY_LEN]) -> AgentKey {
        AgentKey(random)
    }

    /// The key as the user copies it.
    pub fn to_text(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    /// The key from [`AgentKey::to_text`], space around it ignored.
    pub fn parse(text: &str) -> Option<AgentKey> {
        let bytes = URL_SAFE_NO_PAD.decode(text.trim()).ok()?;
        bytes.try_into().ok().map(AgentKey)
    }

    /// Shows to have the key, for these two nonces only. The parts are
    /// of fixed length, so one cannot pass for another.
    fn proof(&self, side: Side, agent: &[u8; NONCE_LEN], page: &[u8; NONCE_LEN]) -> Vec<u8> {
        let mut hash = Sha256::new();
        hash.update(self.0);
        hash.update([side as u8]);
        hash.update(agent);
        hash.update(page);
        hash.finalize().to_vec()
    }
}

/// Who proves something: one side's proof must not do for the other.
#[derive(Clone, Copy)]
enum Side {
    Agent = b'A' as isize,
    Page = b'P' as isize,
}

/// The page's answer to the nonce `agent`, with its own nonce `page`.
pub fn answer(key: &AgentKey, agent: &[u8; NONCE_LEN], page: &[u8; NONCE_LEN]) -> Vec<u8> {
    let mut out = page.to_vec();
    out.extend(key.proof(Side::Page, agent, page));
    out
}

/// The page's nonce from its [`answer`], if that shows it has the key.
pub fn proven(key: &AgentKey, agent: &[u8; NONCE_LEN], answer: &[u8]) -> Option<[u8; NONCE_LEN]> {
    let (page, proof) = answer.split_first_chunk::<NONCE_LEN>()?;
    (proof == key.proof(Side::Page, agent, page)).then_some(*page)
}

/// The agent's side of the introduction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Welcome {
    /// The programs the agent runs.
    pub programs: Vec<String>,
}

impl Welcome {
    /// The welcome with the proof for these nonces.
    pub fn encode(
        &self,
        key: &AgentKey,
        agent: &[u8; NONCE_LEN],
        page: &[u8; NONCE_LEN],
    ) -> Vec<u8> {
        let mut out = key.proof(Side::Agent, agent, page);
        put_strs(&mut out, &self.programs);
        out
    }

    /// None unless the sender has the key.
    pub fn decode(
        bytes: &[u8],
        key: &AgentKey,
        agent: &[u8; NONCE_LEN],
        page: &[u8; NONCE_LEN],
    ) -> Option<Welcome> {
        let (proof, rest) = bytes.split_at_checked(PROOF_LEN)?;
        if proof != key.proof(Side::Agent, agent, page) {
            return None;
        }
        let mut r = Reader(rest);
        let programs = r.list(Reader::string)?;
        r.is_done().then_some(Welcome { programs })
    }
}

/// A [`Program`] as the page asks for it: without the native command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Which of the agent's programs.
    pub name: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Files to put where it runs.
    pub inputs: Vec<File>,
    /// Names of the files to send back.
    pub outputs: Vec<String>,
}

impl From<Program> for Request {
    fn from(program: Program) -> Request {
        Request {
            name: program.name,
            args: program.args,
            inputs: program.inputs,
            outputs: program.outputs,
        }
    }
}

impl Request {
    /// The program to start for this: `command`, then the arguments.
    pub fn into_program(self, command: Vec<String>) -> Program {
        Program {
            name: self.name,
            command,
            args: self.args,
            inputs: self.inputs,
            outputs: self.outputs,
        }
    }

    /// The request as a message.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_str(&mut out, &self.name);
        put_strs(&mut out, &self.args);
        put_len(&mut out, self.inputs.len());
        for file in &self.inputs {
            put_file(&mut out, file);
        }
        put_strs(&mut out, &self.outputs);
        out
    }

    /// What [`Request::encode`] wrote; None for anything else.
    pub fn decode(bytes: &[u8]) -> Option<Request> {
        let mut r = Reader(bytes);
        let request = Request {
            name: r.string()?,
            args: r.list(Reader::string)?,
            inputs: r.list(file)?,
            outputs: r.list(Reader::string)?,
        };
        r.is_done().then_some(request)
    }
}

impl Event {
    /// The event as a message.
    pub fn encode(&self) -> Vec<u8> {
        let (tag, body) = match self {
            Event::Out(bytes) => (OUT, bytes.clone()),
            Event::Err(bytes) => (ERR, bytes.clone()),
            Event::Output(file) => {
                let mut body = Vec::new();
                put_file(&mut body, file);
                (OUTPUT, body)
            }
            Event::Ended(Ok(())) => (DONE, Vec::new()),
            Event::Ended(Err(problem)) => (FAILED, problem.clone().into_bytes()),
        };
        let mut out = vec![tag];
        out.extend(body);
        out
    }

    /// What [`Event::encode`] wrote; None for anything else.
    pub fn decode(bytes: &[u8]) -> Option<Event> {
        let mut r = Reader(bytes);
        let event = match r.byte()? {
            OUT => Event::Out(r.rest()),
            ERR => Event::Err(r.rest()),
            OUTPUT => Event::Output(file(&mut r)?),
            DONE => Event::Ended(Ok(())),
            FAILED => Event::Ended(Err(String::from_utf8(r.rest()).ok()?)),
            _ => return None,
        };
        r.is_done().then_some(event)
    }
}

fn put_file(out: &mut Vec<u8>, file: &File) {
    put_str(out, &file.name);
    put_bytes(out, &file.bytes);
}

fn file(r: &mut Reader) -> Option<File> {
    Some(File {
        name: r.string()?,
        bytes: r.bytes()?.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGENT: [u8; NONCE_LEN] = [1; NONCE_LEN];
    const PAGE: [u8; NONCE_LEN] = [2; NONCE_LEN];

    fn key(byte: u8) -> AgentKey {
        AgentKey::new([byte; KEY_LEN])
    }

    #[test]
    fn keys_survive_copy_and_paste() {
        let text = key(7).to_text();
        let cases = [
            (format!(" {text}\n"), Some(key(7))),
            (text[1..].to_owned(), None),
            ("not a key!".to_owned(), None),
            (String::new(), None),
        ];
        for (text, want) in cases {
            assert_eq!(AgentKey::parse(&text), want, "{text:?}");
        }
        assert_eq!(format!("{:?}", key(7)), "AgentKey(..)");
    }

    #[test]
    fn only_who_has_the_key_is_believed() {
        let answered = answer(&key(7), &AGENT, &PAGE);
        let cases = [
            ("the same key and nonce", key(7), AGENT, Some(PAGE)),
            ("another key", key(8), AGENT, None),
            ("an answer from another time", key(7), [3; NONCE_LEN], None),
        ];
        for (name, key, nonce, want) in cases {
            assert_eq!(proven(&key, &nonce, &answered), want, "{name}");
        }
    }

    #[test]
    fn the_page_knows_its_agent() {
        let welcome = Welcome {
            programs: vec!["lilypond".into(), "nmap".into()],
        };
        let sent = welcome.encode(&key(7), &AGENT, &PAGE);
        let mut echoed = answer(&key(7), &AGENT, &PAGE).split_off(NONCE_LEN);
        put_len(&mut echoed, 0);
        let cases = [
            ("the agent", &sent, key(7), Some(welcome)),
            ("an agent with another key", &sent, key(8), None),
            ("the page's own proof sent back", &echoed, key(7), None),
        ];
        for (name, bytes, key, want) in cases {
            assert_eq!(Welcome::decode(bytes, &key, &AGENT, &PAGE), want, "{name}");
        }
    }

    #[test]
    fn requests_and_events_arrive_as_sent() {
        let request = Request {
            name: "lilypond".into(),
            args: vec!["--output=score".into(), "score.ly".into()],
            inputs: vec![File {
                name: "score.ly".into(),
                bytes: b"{ c' }".to_vec(),
            }],
            outputs: vec!["score.pdf".into()],
        };
        let sent = request.encode();
        assert_eq!(Request::decode(&sent), Some(request));
        assert_eq!(Request::decode(&sent[..sent.len() - 1]), None, "cut short");

        let events = [
            Event::Out(vec![0, 255]),
            Event::Err(b"warning".to_vec()),
            Event::Output(File {
                name: "score.pdf".into(),
                bytes: b"%PDF".to_vec(),
            }),
            Event::Ended(Ok(())),
            Event::Ended(Err("exit status: 1".into())),
        ];
        for event in events {
            assert_eq!(Event::decode(&event.encode()), Some(event));
        }
        assert_eq!(Event::decode(b"?"), None, "unknown");
    }
}
