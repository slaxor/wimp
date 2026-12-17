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
}

const HELLO: u8 = b'H';
const WELCOME: u8 = b'M';
const WINDOW: u8 = b'W';
const CLOSED: u8 = b'C';
const EDIT: u8 = b'E';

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
    fn damaged_messages_are_none() {
        let cases: [&[u8]; 5] = [
            b"",
            b"X",
            b"C\x00\x00",
            b"C\x00\x00\x00\x00\x00\x00\x00\x01!",
            b"W\x00",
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
