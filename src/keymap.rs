//! Key bindings in the spirit of Zap's Keys file, one per line:
//! `[s][c]Key  COMMAND[:COMMAND...]`, `s` = Shift, `c` = Ctrl, `|` comments.

use std::collections::HashMap;
use std::fmt;

use crate::command::{self, Call};

/// A key independent of modifiers. Letters and digits only reach the
/// keymap together with Ctrl; plain typing is inserted directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Backspace,
    Delete,
    Insert,
    Return,
    Tab,
    Escape,
    Space,
    F(u8),
    Char(char),
}

/// A key with the modifiers held while pressing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Stroke {
    pub key: Key,
    pub ctrl: bool,
    pub shift: bool,
}

const LABELS: [(Key, &str); 15] = [
    (Key::Left, "Left"),
    (Key::Right, "Right"),
    (Key::Up, "Up"),
    (Key::Down, "Down"),
    (Key::Home, "Home"),
    (Key::End, "End"),
    (Key::PageUp, "PgUp"),
    (Key::PageDown, "PgDn"),
    (Key::Backspace, "BkSp"),
    (Key::Delete, "Del"),
    (Key::Insert, "Ins"),
    (Key::Return, "Return"),
    (Key::Tab, "Tab"),
    (Key::Escape, "Esc"),
    (Key::Space, "Space"),
];

const NAMED: [(&str, Key); 15] = [
    ("Left", Key::Left),
    ("Right", Key::Right),
    ("Up", Key::Up),
    ("Down", Key::Down),
    ("Home", Key::Home),
    ("End", Key::End),
    ("PageUp", Key::PageUp),
    ("PageDown", Key::PageDown),
    ("Backspace", Key::Backspace),
    ("Delete", Key::Delete),
    ("Insert", Key::Insert),
    ("Return", Key::Return),
    ("Tab", Key::Tab),
    ("Escape", Key::Escape),
    ("Space", Key::Space),
];

impl Stroke {
    /// `key` without modifiers.
    pub const fn plain(key: Key) -> Self {
        Self {
            key,
            shift: false,
            ctrl: false,
        }
    }

    /// Short label as RISC OS menus show shortcuts: `^` Ctrl, `↑` Shift,
    /// e.g. `F3`, `^K`, `↑^F2`.
    pub fn label(&self) -> String {
        let key = match self.key {
            Key::F(n) => format!("F{n}"),
            Key::Char(c) => c.to_ascii_uppercase().to_string(),
            named => LABELS
                .iter()
                .find(|(k, _)| *k == named)
                .map_or("?", |(_, l)| *l)
                .to_string(),
        };
        format!(
            "{}{}{key}",
            if self.shift { "↑" } else { "" },
            if self.ctrl { "^" } else { "" }
        )
    }

    fn modifiers(&self) -> usize {
        usize::from(self.shift) + usize::from(self.ctrl)
    }

    /// Parses Zap-style names like `F3`, `sLeft`, `cK`, `scF2`.
    pub fn parse(token: &str) -> Option<Self> {
        let split = token.find(|c: char| c != 's' && c != 'c')?;
        let (mods, name) = token.split_at(split);
        let (shift, ctrl) = (mods.contains('s'), mods.contains('c'));
        if mods.len() != usize::from(shift) + usize::from(ctrl) {
            return None;
        }
        Some(Self {
            key: parse_key(name)?,
            shift,
            ctrl,
        })
    }
}

fn parse_key(name: &str) -> Option<Key> {
    if let Some((_, key)) = NAMED.iter().find(|(n, _)| *n == name) {
        return Some(*key);
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=12).contains(&n).then_some(Key::F(n));
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_uppercase() || c.is_ascii_digit() => {
            Some(Key::Char(c.to_ascii_lowercase()))
        }
        _ => None,
    }
}

/// Keys-file notation, as accepted by [`Stroke::parse`].
impl fmt::Display for Stroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = format!(
            "{}{}",
            if self.shift { "s" } else { "" },
            if self.ctrl { "c" } else { "" }
        );
        match self.key {
            Key::F(n) => write!(f, "{prefix}F{n}"),
            Key::Char(c) => write!(f, "{prefix}{}", c.to_ascii_uppercase()),
            named => {
                let name = NAMED
                    .iter()
                    .find(|(_, k)| *k == named)
                    .map_or("?", |(n, _)| *n);
                write!(f, "{prefix}{name}")
            }
        }
    }
}

/// A key press as LEARN records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keypress {
    Stroke(Stroke),
    Char(char),
}

/// Learned key sequences, shared by all windows for the session.
#[derive(Debug, Default)]
pub struct Macros {
    /// The last sequence learned with LEARN, replayed by EXECUTE.
    pub learned: Vec<Keypress>,
    /// Keys bound to learned sequences with BINDTOKEY.
    pub bound: HashMap<Stroke, Vec<Keypress>>,
}

/// A parse error with its 1-based line number.
#[derive(Debug, PartialEq, Eq)]
pub struct KeymapError {
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for KeymapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "keys line {}: {}", self.line, self.msg)
    }
}

impl std::error::Error for KeymapError {}

/// Strokes bound to command sequences.
#[derive(Debug, Default)]
pub struct Keymap {
    bindings: HashMap<Stroke, Vec<Call>>,
}

impl Keymap {
    /// Parses a keys source; later lines override earlier ones.
    pub fn parse(src: &str) -> Result<Self, KeymapError> {
        let mut bindings = HashMap::new();
        for (i, raw) in src.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('|') {
                continue;
            }
            let err = |msg: String| KeymapError { line: i + 1, msg };
            let (token, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let stroke =
                Stroke::parse(token).ok_or_else(|| err(format!("unknown key {token:?}")))?;
            let calls = command::parse(rest).map_err(|e| err(e.0))?;
            bindings.insert(stroke, calls);
        }
        Ok(Self { bindings })
    }

    /// Commands bound to `stroke`.
    pub fn get(&self, stroke: &Stroke) -> Option<&[Call]> {
        self.bindings.get(stroke).map(Vec::as_slice)
    }

    /// All bindings, ordered by key.
    pub fn bindings(&self) -> Vec<(Stroke, &[Call])> {
        let mut all: Vec<_> = self
            .bindings
            .iter()
            .map(|(s, c)| (*s, c.as_slice()))
            .collect();
        all.sort_by_key(|(s, _)| *s);
        all
    }

    /// The handiest key running exactly `calls`: fewest modifiers first.
    pub fn key_for(&self, calls: &[Call]) -> Option<Stroke> {
        self.bindings
            .iter()
            .filter(|(_, c)| c.as_slice() == calls)
            .map(|(s, _)| *s)
            .min_by_key(|s| (s.modifiers(), *s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(key: Key, shift: bool, ctrl: bool) -> Stroke {
        Stroke { key, shift, ctrl }
    }

    #[test]
    fn parses_stroke_names() {
        let cases = [
            ("F3", Some(stroke(Key::F(3), false, false))),
            ("sLeft", Some(stroke(Key::Left, true, false))),
            ("cK", Some(stroke(Key::Char('k'), false, true))),
            ("scF12", Some(stroke(Key::F(12), true, true))),
            ("csUp", Some(stroke(Key::Up, true, true))),
            ("PageDown", Some(stroke(Key::PageDown, false, false))),
            ("F13", None),
            ("ssLeft", None),
            ("cfoo", None),
            ("sc", None),
        ];
        for (token, want) in cases {
            assert_eq!(Stroke::parse(token), want, "{token:?}");
        }
    }

    #[test]
    fn binds_command_sequences() {
        let km =
            Keymap::parse("| comment\nF3 SAVE\ncD DELLINE:UP\ncD DELLINE\n").expect("keys parse");
        let names = |s: Stroke| {
            km.get(&s)
                .map(|calls| calls.iter().map(|c| c.name.as_str()).collect::<Vec<_>>())
        };
        let cases = [
            (Stroke::plain(Key::F(3)), Some(vec!["SAVE"])),
            (stroke(Key::Char('d'), false, true), Some(vec!["DELLINE"])),
            (Stroke::plain(Key::F(4)), None),
        ];
        for (s, want) in cases {
            assert_eq!(names(s), want, "{s:?}");
        }
    }

    #[test]
    fn reports_line_of_error() {
        let cases = [
            ("F3 SAVE\nBogus SAVE\n", 2, "unknown key"),
            ("F3 DELETE \"PREV\n", 1, "unterminated"),
        ];
        for (src, line, msg) in cases {
            let err = Keymap::parse(src).expect_err("must be rejected");
            assert_eq!(err.line, line, "{src:?}");
            assert!(err.msg.contains(msg), "{src:?}: {err}");
        }
    }

    #[test]
    fn display_round_trips_and_labels() {
        let cases = [
            (stroke(Key::F(3), false, false), "F3", "F3"),
            (stroke(Key::Char('k'), false, true), "cK", "^K"),
            (stroke(Key::F(2), true, true), "scF2", "↑^F2"),
            (stroke(Key::PageDown, true, false), "sPageDown", "↑PgDn"),
        ];
        for (s, token, label) in cases {
            assert_eq!(
                (s.to_string(), s.label()),
                (token.to_string(), label.to_string()),
                "{s:?}"
            );
            assert_eq!(Stroke::parse(token), Some(s), "{token} parses back");
        }
    }

    #[test]
    fn finds_handiest_key() {
        let km = Keymap::parse("cS SEARCHFORWARD\nF4 SEARCHFORWARD\nsF4 REPLACE\nF3 SAVE:UP\n")
            .expect("keys parse");
        let calls = |src: &str| command::parse(src).expect("valid command");
        let cases = [
            ("SEARCHFORWARD", Some("F4")),
            ("REPLACE", Some("↑F4")),
            ("SAVE:UP", Some("F3")),
            ("SAVE", None),
        ];
        for (src, want) in cases {
            assert_eq!(
                km.key_for(&calls(src)).map(|s| s.label()).as_deref(),
                want,
                "{src}"
            );
        }
    }
}
