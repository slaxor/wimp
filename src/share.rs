// SPDX-License-Identifier: GPL-3.0-only
//! Sharing a session: the owner's windows shown to guests in their
//! browsers, live, through a relay that only ever sees ciphertext.
//!
//! The owner keeps a [`Owner`]: a secret that proves to the relay who
//! hosts the session, and the key everything is sealed with. Guests get
//! a link `https://<host>/<id>#<key>`: the id names the session, the
//! key stays in the fragment, which browsers never send to a server.
//! The id is a hash of the secret, so the relay can check the host
//! without keeping anything.
//!
//! The owner's browser is the authority: guests send their changes to
//! it ([`Message::Edit`]), it applies them in the order they arrive and
//! sends every window as it then is to all guests ([`Message::Window`]).
//!
//! It also lends its mounts, as far as their [`Mode`] lets it
//! ([`Message::Offer`]). A guest asks for a directory
//! ([`Message::Ask`]); the owner answers with what is in it and URLs it
//! signed for a few minutes ([`Message::Grant`]): each file's contents,
//! deleting it, putting new files there. The guest goes to the bucket
//! with those, never with the owner's keys.
//!
//! ```
//! use wimp::share::{Guest, Message, Owner};
//!
//! let owner = Owner::new([7; 64]);
//! let link = owner.link("https://riscos.example.org");
//! let (path, fragment) = link["https://riscos.example.org".len()..]
//!     .split_once('#')
//!     .expect("a fragment");
//! let guest = Guest::from_location(path, fragment).expect("a session link");
//! assert_eq!(guest.id, owner.id());
//!
//! let sealed = owner.key.seal([1; 12], &Message::Closed { window: 3 }.encode());
//! let opened = guest.key.open(&sealed).and_then(|m| Message::decode(&m));
//! assert_eq!(opened, Some(Message::Closed { window: 3 }));
//! ```

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// Bytes of the owner's secret and of the key.
const KEY_LEN: usize = 32;
/// Bytes of the nonce in front of each sealed message.
const NONCE_LEN: usize = 12;
/// Characters of an id: an unpadded base64url SHA-256.
const ID_LEN: usize = 43;

/// The key messages are sealed with: AES-256-GCM.
#[derive(Clone, PartialEq, Eq)]
pub struct Key([u8; KEY_LEN]);

impl Key {
    /// `plain` sealed with `nonce`, which must never repeat for a key:
    /// the nonce, then the ciphertext and its tag.
    pub fn seal(&self, nonce: [u8; NONCE_LEN], plain: &[u8]) -> Vec<u8> {
        let sealed = self
            .cipher()
            .encrypt(&Nonce::from(nonce), plain)
            .expect("AES-GCM seals messages of any size the relay passes");
        [nonce.as_slice(), &sealed].concat()
    }

    /// What [`Key::seal`] sealed; None if it was sealed with another key
    /// or changed on the way.
    pub fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        let (nonce, sealed) = sealed.split_first_chunk::<NONCE_LEN>()?;
        self.cipher().decrypt(&Nonce::from(*nonce), sealed).ok()
    }

    fn cipher(&self) -> Aes256Gcm {
        Aes256Gcm::new(&self.0.into())
    }

    fn text(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    fn parse(text: &str) -> Option<Key> {
        URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok().map(Key)
    }
}

/// The key is a secret: never shown in debug output.
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

/// What the owner of a shared session keeps, in their browser only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    secret: Secret,
    /// The key the session's messages are sealed with.
    pub key: Key,
}

#[derive(Clone, PartialEq, Eq)]
struct Secret([u8; KEY_LEN]);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl Owner {
    /// A new session from 64 random bytes: secret, then key.
    pub fn new(random: [u8; 2 * KEY_LEN]) -> Owner {
        let (secret, key) = random.split_at(KEY_LEN);
        Owner {
            secret: Secret(secret.try_into().expect("half of 64 bytes")),
            key: Key(key.try_into().expect("half of 64 bytes")),
        }
    }

    /// The session's name: the hash of the secret.
    pub fn id(&self) -> String {
        id_of(&self.secret.0)
    }

    /// What the host shows the relay to be let in: the secret itself.
    pub fn proof(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.secret.0)
    }

    /// The link for guests at `origin`, e.g. `https://riscos.example.org`.
    pub fn link(&self, origin: &str) -> String {
        format!("{origin}/{}#{}", self.id(), self.key.text())
    }

    /// The owner as kept in the browser: secret and key.
    pub fn to_text(&self) -> String {
        format!("{}.{}", self.proof(), self.key.text())
    }

    /// What [`Owner::to_text`] wrote.
    pub fn parse(text: &str) -> Option<Owner> {
        let (secret, key) = text.split_once('.')?;
        let secret = URL_SAFE_NO_PAD.decode(secret).ok()?.try_into().ok()?;
        Some(Owner {
            secret: Secret(secret),
            key: Key::parse(key)?,
        })
    }
}

/// A guest's view of a session: what the link says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guest {
    /// The session's name.
    pub id: String,
    /// The key from the link's fragment.
    pub key: Key,
}

impl Guest {
    /// The session a page's path (`/<id>`) and fragment (the key, with or
    /// without its `#`) name; None for any other page.
    pub fn from_location(path: &str, fragment: &str) -> Option<Guest> {
        let id = path.strip_prefix('/').filter(|id| is_id(id))?;
        let fragment = fragment.strip_prefix('#').unwrap_or(fragment);
        Some(Guest {
            id: id.to_owned(),
            key: Key::parse(fragment)?,
        })
    }
}

/// Whether `proof` is the secret whose hash is `id`: the relay's check
/// of a host.
pub fn proves(id: &str, proof: &str) -> bool {
    URL_SAFE_NO_PAD
        .decode(proof)
        .is_ok_and(|secret| id_of(&secret) == id)
}

/// Whether `text` could be a session's id.
pub fn is_id(text: &str) -> bool {
    text.len() == ID_LEN
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn id_of(secret: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(secret))
}

/// A frame between host and relay: the guest it is from or for (0: for
/// all guests), then the sealed message.
pub fn frame(peer: u32, sealed: &[u8]) -> Vec<u8> {
    [peer.to_be_bytes().as_slice(), sealed].concat()
}

/// The guest and the sealed message of a [`frame`].
pub fn unframe(frame: &[u8]) -> Option<(u32, &[u8])> {
    let (peer, sealed) = frame.split_first_chunk::<4>()?;
    Some((u32::from_be_bytes(*peer), sealed))
}

/// Where a window is on the host's page, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
}

/// What host and guests tell each other, sealed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// A guest arrived and wants every window.
    Hello,
    /// The host's answer to [`Message::Hello`], before the windows: the
    /// guest's number, by which it finds its own edits in
    /// [`Message::Window`].
    Welcome {
        /// The guest's number at the relay.
        guest: u32,
    },
    /// A window of the host's as it is now: new or changed.
    Window {
        /// The host's number for the window.
        window: u64,
        /// Where the host has it.
        spot: Spot,
        /// The guest whose edit made the window so, 0 for the host.
        by: u32,
        /// Which of that guest's edits.
        edit: u32,
        /// What [`crate::app::View::snapshot`] gives for it.
        snapshot: Vec<u8>,
    },
    /// The host closed a window.
    Closed {
        /// The host's number for the window.
        window: u64,
    },
    /// A guest changed a window of the host's to this.
    Edit {
        /// The host's number for the window.
        window: u64,
        /// Counts the guest's edits of the window, from 1.
        edit: u32,
        /// The window's snapshot after the change.
        snapshot: Vec<u8>,
    },
    /// A guest opened a window: the host opens it, for everyone.
    Open {
        /// What the window shows.
        snapshot: Vec<u8>,
    },
    /// A guest closed a window of the host's: the host closes it, for
    /// everyone.
    Shut {
        /// The host's number for the window.
        window: u64,
    },
    /// The host's mounts the guests may use, and how; all of them each
    /// time, none once the host stops lending.
    Offer {
        /// Mount name and mode, e.g. `("shared", Mode::Read)`.
        mounts: Vec<(String, Mode)>,
    },
    /// A guest asks what is in a directory of a lent mount, and for the
    /// URLs to use it.
    Ask {
        /// The guest's number for the question, in the answer.
        id: u32,
        /// The directory, e.g. `/shared/noten`.
        dir: String,
    },
    /// The host's answer to [`Message::Ask`].
    Grant {
        /// The question's number.
        id: u32,
        /// What the guest may have of the directory.
        grant: Grant,
    },
}

impl Message {
    /// What the message is, in a line, without its contents: for a log.
    pub fn summary(&self) -> String {
        match self {
            Message::Hello => "Hello".into(),
            Message::Welcome { guest } => format!("Welcome {guest}"),
            Message::Window {
                window,
                by,
                edit,
                snapshot,
                ..
            } => format!(
                "Window {window} (by {by}, edit {edit}, {} bytes)",
                snapshot.len()
            ),
            Message::Closed { window } => format!("Closed {window}"),
            Message::Edit {
                window,
                edit,
                snapshot,
            } => format!("Edit {window} #{edit} ({} bytes)", snapshot.len()),
            Message::Open { snapshot } => format!("Open ({} bytes)", snapshot.len()),
            Message::Shut { window } => format!("Shut {window}"),
            Message::Offer { mounts } => {
                let lent: Vec<String> = mounts
                    .iter()
                    .map(|(name, mode)| format!("{name} {}", mode.name()))
                    .collect();
                format!("Offer [{}]", lent.join(", "))
            }
            Message::Ask { id, dir } => format!("Ask {id} {dir}"),
            Message::Grant { id, grant } if !grant.problem.is_empty() => {
                format!("Grant {id} {}: {}", grant.dir, grant.problem)
            }
            Message::Grant { id, grant } => format!(
                "Grant {id} {}: {} entries{}",
                grant.dir,
                grant.entries.len(),
                if grant.upload.is_some() {
                    ", upload"
                } else {
                    ""
                }
            ),
        }
    }
}

/// What guests may do in a mount the host lends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Not lent.
    #[default]
    None,
    /// List and read.
    Read,
    /// Put files in, see nothing: a drop box.
    Write,
    /// Everything: list, read, write, delete.
    ReadWrite,
}

impl Mode {
    /// The mode for `none`, `ro`, `wo` or `rw`.
    pub fn parse(name: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.name() == name)
    }

    /// The mode's name in a mount table.
    pub fn name(self) -> &'static str {
        match self {
            Mode::None => "none",
            Mode::Read => "ro",
            Mode::Write => "wo",
            Mode::ReadWrite => "rw",
        }
    }

    /// Whether guests may list and read.
    pub fn reads(self) -> bool {
        matches!(self, Mode::Read | Mode::ReadWrite)
    }

    /// Whether guests may put files in.
    pub fn writes(self) -> bool {
        matches!(self, Mode::Write | Mode::ReadWrite)
    }

    /// Whether guests may delete.
    pub fn deletes(self) -> bool {
        self == Mode::ReadWrite
    }

    const ALL: [Mode; 4] = [Mode::None, Mode::Read, Mode::Write, Mode::ReadWrite];

    fn from_byte(byte: u8) -> Option<Mode> {
        Mode::ALL.get(usize::from(byte)).copied()
    }

    fn byte(self) -> u8 {
        match self {
            Mode::None => 0,
            Mode::Read => 1,
            Mode::Write => 2,
            Mode::ReadWrite => 3,
        }
    }
}

/// A directory of a lent mount as the host lets a guest have it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grant {
    /// The directory asked for.
    pub dir: String,
    /// Why there is nothing, if so: not lent, not there.
    pub problem: String,
    /// What is in it, if the mode reads.
    pub entries: Vec<Granted>,
    /// How to put files in it, if the mode writes.
    pub upload: Option<Upload>,
}

/// An entry of a [`Grant`], with what may be done to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Granted {
    /// The entry's name in the directory.
    pub name: String,
    /// Whether it is a directory.
    pub dir: bool,
    /// A signed URL that GETs a file's contents; empty for none.
    pub get: String,
    /// A signed URL that DELETEs the file, or a directory's marker;
    /// empty for none.
    pub delete: String,
}

/// A signed POST form that puts files below a directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Upload {
    /// Where the form goes: the bucket's URL.
    pub url: String,
    /// The bucket's keys start so below the directory, e.g.
    /// `projects/noten/`.
    pub key: String,
    /// The form's fields besides `key` and `file`, in order.
    pub fields: Vec<(String, String)>,
}

const HELLO: u8 = b'H';
const WELCOME: u8 = b'M';
const WINDOW: u8 = b'W';
const CLOSED: u8 = b'C';
const EDIT: u8 = b'E';
const OFFER: u8 = b'O';
const ASK: u8 = b'A';
const GRANT: u8 = b'G';
const OPEN: u8 = b'N';
const SHUT: u8 = b'S';

impl Message {
    /// The message as bytes, before sealing.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Message::Hello => out.push(HELLO),
            Message::Welcome { guest } => {
                out.push(WELCOME);
                out.extend(guest.to_be_bytes());
            }
            Message::Window {
                window,
                spot,
                by,
                edit,
                snapshot,
            } => {
                out.push(WINDOW);
                out.extend(window.to_be_bytes());
                out.extend(spot.x.to_be_bytes());
                out.extend(spot.y.to_be_bytes());
                out.extend(spot.w.to_be_bytes());
                out.extend(spot.h.to_be_bytes());
                out.extend(by.to_be_bytes());
                out.extend(edit.to_be_bytes());
                out.extend(snapshot);
            }
            Message::Closed { window } => {
                out.push(CLOSED);
                out.extend(window.to_be_bytes());
            }
            Message::Edit {
                window,
                edit,
                snapshot,
            } => {
                out.push(EDIT);
                out.extend(window.to_be_bytes());
                out.extend(edit.to_be_bytes());
                out.extend(snapshot);
            }
            Message::Open { snapshot } => {
                out.push(OPEN);
                out.extend(snapshot);
            }
            Message::Shut { window } => {
                out.push(SHUT);
                out.extend(window.to_be_bytes());
            }
            Message::Offer { mounts } => {
                out.push(OFFER);
                put_len(&mut out, mounts.len());
                for (name, mode) in mounts {
                    put_str(&mut out, name);
                    out.push(mode.byte());
                }
            }
            Message::Ask { id, dir } => {
                out.push(ASK);
                out.extend(id.to_be_bytes());
                put_str(&mut out, dir);
            }
            Message::Grant { id, grant } => {
                out.push(GRANT);
                out.extend(id.to_be_bytes());
                put_grant(&mut out, grant);
            }
        }
        out
    }

    /// What [`Message::encode`] wrote; None for anything else.
    pub fn decode(bytes: &[u8]) -> Option<Message> {
        let (&tag, rest) = bytes.split_first()?;
        let mut r = Reader(rest);
        let message = match tag {
            HELLO => Message::Hello,
            WELCOME => Message::Welcome {
                guest: u32::from_be_bytes(r.take()?),
            },
            WINDOW => Message::Window {
                window: u64::from_be_bytes(r.take()?),
                spot: Spot {
                    x: i32::from_be_bytes(r.take()?),
                    y: i32::from_be_bytes(r.take()?),
                    w: u32::from_be_bytes(r.take()?),
                    h: u32::from_be_bytes(r.take()?),
                },
                by: u32::from_be_bytes(r.take()?),
                edit: u32::from_be_bytes(r.take()?),
                snapshot: r.rest(),
            },
            CLOSED => Message::Closed {
                window: u64::from_be_bytes(r.take()?),
            },
            EDIT => Message::Edit {
                window: u64::from_be_bytes(r.take()?),
                edit: u32::from_be_bytes(r.take()?),
                snapshot: r.rest(),
            },
            OPEN => Message::Open { snapshot: r.rest() },
            SHUT => Message::Shut {
                window: u64::from_be_bytes(r.take()?),
            },
            OFFER => Message::Offer {
                mounts: r.list(|r| Some((r.string()?, Mode::from_byte(r.byte()?)?)))?,
            },
            ASK => Message::Ask {
                id: u32::from_be_bytes(r.take()?),
                dir: r.string()?,
            },
            GRANT => Message::Grant {
                id: u32::from_be_bytes(r.take()?),
                grant: r.grant()?,
            },
            _ => return None,
        };
        r.0.is_empty().then_some(message)
    }
}

/// Reads a message front to back.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, tail) = self.0.split_first_chunk::<N>()?;
        self.0 = tail;
        Some(*head)
    }

    fn rest(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.0).to_vec()
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take::<1>()?[0])
    }

    fn string(&mut self) -> Option<String> {
        let len = usize::try_from(u32::from_be_bytes(self.take()?)).ok()?;
        let (text, tail) = self.0.split_at_checked(len)?;
        self.0 = tail;
        String::from_utf8(text.to_vec()).ok()
    }

    /// A count, then that many of what `item` reads.
    fn list<T>(&mut self, item: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let len = u32::from_be_bytes(self.take()?);
        (0..len).map(|_| item(self)).collect()
    }

    fn grant(&mut self) -> Option<Grant> {
        Some(Grant {
            dir: self.string()?,
            problem: self.string()?,
            entries: self.list(|r| {
                Some(Granted {
                    name: r.string()?,
                    dir: r.byte()? == 1,
                    get: r.string()?,
                    delete: r.string()?,
                })
            })?,
            upload: match self.byte()? {
                0 => None,
                _ => Some(Upload {
                    url: self.string()?,
                    key: self.string()?,
                    fields: self.list(|r| Some((r.string()?, r.string()?)))?,
                }),
            },
        })
    }
}

fn put_len(out: &mut Vec<u8>, len: usize) {
    let len = u32::try_from(len).expect("fewer than 4 Gi items in a message");
    out.extend(len.to_be_bytes());
}

fn put_str(out: &mut Vec<u8>, text: &str) {
    put_len(out, text.len());
    out.extend(text.as_bytes());
}

fn put_grant(out: &mut Vec<u8>, grant: &Grant) {
    put_str(out, &grant.dir);
    put_str(out, &grant.problem);
    put_len(out, grant.entries.len());
    for entry in &grant.entries {
        put_str(out, &entry.name);
        out.push(u8::from(entry.dir));
        put_str(out, &entry.get);
        put_str(out, &entry.delete);
    }
    match &grant.upload {
        None => out.push(0),
        Some(upload) => {
            out.push(1);
            put_str(out, &upload.url);
            put_str(out, &upload.key);
            put_len(out, upload.fields.len());
            for (name, value) in &upload.fields {
                put_str(out, name);
                put_str(out, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner() -> Owner {
        let mut random = [0; 64];
        random.iter_mut().zip(0..).for_each(|(b, i)| *b = i);
        Owner::new(random)
    }

    #[test]
    fn messages_survive_sealing() {
        let spot = Spot {
            x: -8,
            y: 40,
            w: 640,
            h: 480,
        };
        let cases = [
            Message::Hello,
            Message::Welcome { guest: 3 },
            Message::Window {
                window: 1,
                spot,
                by: 2,
                edit: 5,
                snapshot: b"-/home/a\n\x00\xff".to_vec(),
            },
            Message::Window {
                window: u64::MAX,
                spot,
                by: 0,
                edit: 0,
                snapshot: Vec::new(),
            },
            Message::Closed { window: 7 },
            Message::Edit {
                window: 2,
                edit: 1,
                snapshot: b"*\nchanged".to_vec(),
            },
            Message::Open {
                snapshot: b"*\nnew".to_vec(),
            },
            Message::Shut { window: 3 },
            Message::Offer {
                mounts: vec![("shared".into(), Mode::Read), ("drop".into(), Mode::Write)],
            },
            Message::Offer { mounts: Vec::new() },
            Message::Ask {
                id: 4,
                dir: "/shared/n\u{f6}ten".into(),
            },
            Message::Grant {
                id: 4,
                grant: Grant {
                    dir: "/shared/noten".into(),
                    problem: String::new(),
                    entries: vec![
                        Granted {
                            name: "ode,ly".into(),
                            dir: false,
                            get: "https://objs/shared/noten/ode%2Cly?X-Amz-Signature=1".into(),
                            delete: String::new(),
                        },
                        Granted {
                            name: "alt".into(),
                            dir: true,
                            ..Granted::default()
                        },
                    ],
                    upload: Some(Upload {
                        url: "https://objs/shared".into(),
                        key: "noten/".into(),
                        fields: vec![("policy".into(), "e30=".into())],
                    }),
                },
            },
            Message::Grant {
                id: 5,
                grant: Grant {
                    dir: "/home".into(),
                    problem: "not lent".into(),
                    ..Grant::default()
                },
            },
        ];
        let key = owner().key;
        for want in cases {
            let sealed = key.seal([9; 12], &want.encode());
            let got = key.open(&sealed).and_then(|m| Message::decode(&m));
            assert_eq!(got, Some(want.clone()), "{want:?}");
        }
    }

    #[test]
    fn tampered_or_foreign_messages_do_not_open() {
        let key = owner().key;
        let sealed = key.seal([1; 12], b"hello");
        let mut flipped = sealed.clone();
        flipped[14] ^= 1;
        let other = Owner::new([3; 64]).key;
        let cases: [(&str, &Key, &[u8]); 4] = [
            ("flipped bit", &key, &flipped),
            ("other key", &other, &sealed),
            ("cut short", &key, &sealed[..20]),
            ("no nonce", &key, &sealed[..5]),
        ];
        for (label, key, sealed) in cases {
            assert_eq!(key.open(sealed), None, "{label}");
        }
    }

    #[test]
    fn modes_read_back_their_names() {
        let cases = [
            ("none", Mode::None, false, false, false),
            ("ro", Mode::Read, true, false, false),
            ("wo", Mode::Write, false, true, false),
            ("rw", Mode::ReadWrite, true, true, true),
        ];
        for (name, mode, reads, writes, deletes) in cases {
            assert_eq!(Mode::parse(name), Some(mode), "{name}");
            assert_eq!(mode.name(), name);
            assert_eq!(Mode::from_byte(mode.byte()), Some(mode));
            assert_eq!(
                (mode.reads(), mode.writes(), mode.deletes()),
                (reads, writes, deletes),
                "{name}"
            );
        }
        assert_eq!(Mode::parse("rx"), None);
    }

    #[test]
    fn damaged_messages_are_none() {
        let cases: [&[u8]; 8] = [
            b"",
            b"X",
            b"C\x00\x00",
            b"C\x00\x00\x00\x00\x00\x00\x00\x01!",
            b"W\x00",
            b"O\x00\x00\x00\x01\x00\x00\x00\x01a\x09",
            b"A\x00\x00\x00\x01\x00\x00\x00\x09short",
            b"A\x00\x00\x00\x01\x00\x00\x00\x02\xff\xfe",
        ];
        for bytes in cases {
            assert_eq!(Message::decode(bytes), None, "{bytes:?}");
        }
    }

    #[test]
    fn links_name_the_session_and_carry_the_key() {
        let owner = owner();
        let link = owner.link("https://r.example.org");
        let rest = link.strip_prefix("https://r.example.org").expect("origin");
        let (path, fragment) = rest.split_once('#').expect("fragment");
        let id = owner.id();
        let hashed = format!("#{fragment}");
        let cases = [
            ((path, fragment), Some(id.as_str())),
            ((path, hashed.as_str()), Some(id.as_str())),
            (("/", fragment), None),
            ((path, ""), None),
            (("/drawplus", fragment), None),
            ((&format!("/{}x", &id[1..]), "short"), None),
        ];
        for ((path, fragment), want) in cases {
            let got = Guest::from_location(path, fragment);
            assert_eq!(
                got.as_ref().map(|g| g.id.as_str()),
                want,
                "{path} {fragment}"
            );
            if let Some(guest) = got {
                assert_eq!(guest.key, owner.key);
            }
        }
    }

    #[test]
    fn only_the_secret_proves_the_id() {
        let owner = owner();
        let other = Owner::new([5; 64]);
        let cases = [
            (owner.proof(), true),
            (other.proof(), false),
            (owner.id(), false),
            ("not base64!".to_owned(), false),
        ];
        for (proof, want) in cases {
            assert_eq!(proves(&owner.id(), &proof), want, "{proof}");
        }
    }

    #[test]
    fn owners_and_frames_come_back() {
        let owner = owner();
        assert_eq!(Owner::parse(&owner.to_text()), Some(owner.clone()));
        assert_eq!(Owner::parse("no dot"), None);
        let cases: [(u32, &[u8]); 3] = [(0, b""), (1, b"sealed"), (u32::MAX, b"\x00")];
        for (peer, sealed) in cases {
            assert_eq!(unframe(&frame(peer, sealed)), Some((peer, sealed)));
        }
        assert_eq!(unframe(b"abc"), None);
    }
}
