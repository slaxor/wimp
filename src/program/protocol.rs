// SPDX-License-Identifier: GPL-3.0-only
//! What the page and `wimp-agent` say to each other: one WebSocket per
//! program, binary messages.
//!
//! 1. The agent sends a nonce.
//! 2. The page says which program it wants ([`Hello`]). If it was
//!    allowed to before, it has a key for that and shows it, with a
//!    nonce of its own.
//! 3. The agent asks the user, unless they allowed it before. Then it
//!    sends the key, or shows that it has it too ([`welcome`]).
//! 4. The page sends a [`Request`].
//! 5. The agent sends [`Event`]s, the last one [`Event::Ended`].
//!
//! Each page has a key of its own per program ([`AgentKey::of_page`]),
//! which travels once, when the user allows it. From then on another
//! program listening on the agent's port gets no data, and one that
//! passes for the page runs nothing. A page that hangs up stops its
//! program.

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

/// A secret: the agent's own, or one it shares with a page.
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

    /// The page's key for `program`: whoever has it was allowed to run
    /// that and nothing else.
    pub fn of_page(&self, page: &str, program: &str) -> AgentKey {
        let mut what = Vec::new();
        put_str(&mut what, page);
        put_str(&mut what, program);
        let mut hash = Sha256::new();
        hash.update(self.0);
        hash.update(Sha256::digest(&what));
        AgentKey(hash.finalize().into())
    }

    /// The key as it travels to the page.
    pub fn to_bytes(&self) -> [u8; KEY_LEN] {
        self.0
    }

    /// The key as it is kept in a file.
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

/// How a page introduces itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The program it wants to run.
    pub program: String,
    known: Option<([u8; NONCE_LEN], Vec<u8>)>,
}

impl Hello {
    /// A page that was not allowed to run `program` yet.
    pub fn stranger(program: &str) -> Hello {
        Hello {
            program: program.into(),
            known: None,
        }
    }

    /// A page with the key for `program`; `agent` is the agent's nonce,
    /// `page` its own.
    pub fn known(
        program: &str,
        key: &AgentKey,
        agent: &[u8; NONCE_LEN],
        page: &[u8; NONCE_LEN],
    ) -> Hello {
        Hello {
            program: program.into(),
            known: Some((*page, key.proof(Side::Page, agent, page))),
        }
    }

    /// Whether the page says it has a key.
    pub fn is_stranger(&self) -> bool {
        self.known.is_none()
    }

    /// The page's nonce, if it has `key`.
    pub fn proven(&self, key: &AgentKey, agent: &[u8; NONCE_LEN]) -> Option<[u8; NONCE_LEN]> {
        let (page, proof) = self.known.as_ref()?;
        (*proof == key.proof(Side::Page, agent, page)).then_some(*page)
    }

    /// The introduction as a message.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_str(&mut out, &self.program);
        if let Some((page, proof)) = &self.known {
            out.extend(page);
            out.extend(proof);
        }
        out
    }

    /// What [`Hello::encode`] wrote; None for anything else.
    pub fn decode(bytes: &[u8]) -> Option<Hello> {
        let mut r = Reader(bytes);
        let program = r.string()?;
        let rest = r.rest();
        let known = match rest.split_first_chunk::<NONCE_LEN>() {
            Some((page, proof)) if proof.len() == PROOF_LEN => Some((*page, proof.to_vec())),
            _ if rest.is_empty() => None,
            _ => return None,
        };
        Some(Hello { program, known })
    }
}

/// The agent's answer to a page with `key`, for these nonces.
pub fn welcome(key: &AgentKey, agent: &[u8; NONCE_LEN], page: &[u8; NONCE_LEN]) -> Vec<u8> {
    key.proof(Side::Agent, agent, page)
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
    fn every_page_and_program_has_its_own_key() {
        let agent = key(7);
        let score = agent.of_page("https://a.example", "lilypond");
        assert_eq!(score, agent.of_page("https://a.example", "lilypond"));
        let others = [
            agent.clone(),
            key(8).of_page("https://a.example", "lilypond"),
            agent.of_page("https://b.example", "lilypond"),
            agent.of_page("https://a.example", "nmap"),
            agent.of_page("https://a.examplel", "ilypond"),
        ];
        for other in others {
            assert!(score != other);
        }
    }

    #[test]
    fn only_who_has_the_key_is_believed() {
        let known = Hello::known("lilypond", &key(7), &AGENT, &PAGE);
        let stranger = Hello::stranger("lilypond");
        let cases = [
            ("the same key and nonce", &known, key(7), AGENT, Some(PAGE)),
            ("another key", &known, key(8), AGENT, None),
            ("a hello from another time", &known, key(7), PAGE, None),
            ("no key", &stranger, key(7), AGENT, None),
        ];
        for (name, hello, key, nonce, want) in cases {
            assert_eq!(hello.proven(&key, &nonce), want, "{name}");
        }
    }

    #[test]
    fn the_agent_cannot_be_played_with_the_pages_words() {
        let (_, proof) = Hello::known("lilypond", &key(7), &AGENT, &PAGE)
            .known
            .expect("known");
        assert_ne!(proof, welcome(&key(7), &AGENT, &PAGE));
    }

    #[test]
    fn introductions_arrive_as_sent() {
        let known = Hello::known("lilypond", &key(7), &AGENT, &PAGE);
        for hello in [Hello::stranger("nmap"), known.clone()] {
            assert_eq!(Hello::decode(&hello.encode()), Some(hello));
        }
        let sent = known.encode();
        assert_eq!(Hello::decode(&sent[..sent.len() - 1]), None, "cut short");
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
