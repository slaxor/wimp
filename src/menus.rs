// SPDX-License-Identifier: GPL-3.0-only
//! `Menus` source files: menu definitions plus a small preprocessor.
//!
//! ```text
//! | comment
//! #ifdef Devel            (also #ifndef, #else, #endif, "#ifdef | A B" = A or B)
//! .Text.Window "Text"       menu header: name and title
//! =Options.Window         alias for the menu above
//!     "Save"   QUICKSAVE > SAVE      label, command, dynamic submenu
//!     "Misc"   > .Misc               submenu defined elsewhere in the file
//!     -                              separator after the previous entry
//!     *   "help text"                ignored
//! ```
//!
//! ```
//! use wimp::command::Call;
//! use wimp::menus::{MenuSet, Submenu};
//!
//! let src = "\
//! .App \"Draw\"
//!     \"Misc\"     > .Misc
//!     \"Save\"     SAVE > SAVEAS
//!     -
//! #ifdef Devel
//!     \"Debug\"    DEBUG
//! #endif
//! .Misc \"Misc\"
//!     \"Info\"     INFO
//! ";
//! let menus = MenuSet::parse(src, &[]).expect("valid menus");
//! let app = menus.get("App").expect("defined");
//! let labels: Vec<_> = app.entries.iter().map(|e| e.label.as_str()).collect();
//! assert_eq!(labels, ["Misc", "Save"]);
//! assert_eq!(app.entries[1].command, Some(vec![Call::new("SAVE")]));
//! assert_eq!(app.entries[1].submenu, Some(Submenu::Dynamic("SAVEAS".into())));
//! assert!(app.entries[1].separator_after);
//!
//! let devel = MenuSet::parse(src, &["Devel"]).expect("valid menus");
//! assert_eq!(devel.get("App").map(|m| m.entries.len()), Some(3));
//!
//! let typo = MenuSet::parse(".App \"Draw\"\n  \"Find\" FIND \"open\n", &[]);
//! assert_eq!(typo.err().map(|e| e.line), Some(2));
//! ```

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::command::{self, Call};

/// Where an entry's submenu comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submenu {
    /// A menu defined in the file, referenced as `.Name`.
    Menu(String),
    /// A menu or dialogue provided by the program, e.g. `SAVE`, `MODELIST`.
    Dynamic(String),
}

/// One menu entry as written in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The text shown.
    pub label: String,
    /// What choosing it runs; parsed when the file is read.
    pub command: Option<Vec<Call>>,
    /// Where its submenu comes from.
    pub submenu: Option<Submenu>,
    /// Whether a dividing line follows it.
    pub separator_after: bool,
}

/// A named menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuDef {
    /// Shown in the title bar.
    pub title: String,
    /// The entries, top to bottom.
    pub entries: Vec<Entry>,
}

/// All menus of a source file, looked up by name or alias (without the dot).
#[derive(Debug, Default)]
pub struct MenuSet {
    menus: HashMap<String, MenuDef>,
    aliases: HashMap<String, String>,
}

/// A parse error with its 1-based line number.
#[derive(Debug, PartialEq, Eq)]
pub struct MenusError {
    /// 1-based line number.
    pub line: usize,
    /// What is wrong.
    pub msg: String,
}

impl fmt::Display for MenusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "menus line {}: {}", self.line, self.msg)
    }
}

impl std::error::Error for MenusError {}

struct Cond {
    taken: bool,
    in_else: bool,
}

impl MenuSet {
    /// Parses a menus source with the given preprocessor symbols defined.
    pub fn parse(src: &str, defines: &[&str]) -> Result<Self, MenusError> {
        let defined: HashSet<&str> = defines.iter().copied().collect();
        let mut set = Self::default();
        let mut conds: Vec<Cond> = Vec::new();
        let mut current: Option<String> = None;
        for (i, raw) in src.lines().enumerate() {
            let err = |msg: String| MenusError { line: i + 1, msg };
            let line = raw.trim();
            if let Some(directive) = line.strip_prefix('#') {
                preprocess(directive, &defined, &mut conds).map_err(err)?;
                continue;
            }
            if line.is_empty() || line.starts_with('|') || !conds.iter().all(|c| c.taken) {
                continue;
            }
            set.parse_line(line, &mut current).map_err(err)?;
        }
        if !conds.is_empty() {
            return Err(MenusError {
                line: src.lines().count(),
                msg: "missing #endif".into(),
            });
        }
        Ok(set)
    }

    /// Names of all menus, aliases excluded.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.menus.keys().map(String::as_str)
    }

    /// Menu called `name` (or aliased so), without the leading dot.
    pub fn get(&self, name: &str) -> Option<&MenuDef> {
        let name = self.aliases.get(name).map_or(name, String::as_str);
        self.menus.get(name)
    }

    fn parse_line(&mut self, line: &str, current: &mut Option<String>) -> Result<(), String> {
        if let Some(header) = line.strip_prefix('.') {
            let (name, title) = header
                .split_once(char::is_whitespace)
                .unwrap_or((header, ""));
            let title = unquote(title.trim()).unwrap_or_default();
            self.menus.insert(
                name.into(),
                MenuDef {
                    title,
                    entries: Vec::new(),
                },
            );
            *current = Some(name.into());
            return Ok(());
        }
        let name = current.as_ref().ok_or("entry before any menu header")?;
        if let Some(alias) = line.strip_prefix('=') {
            self.aliases.insert(alias.trim().into(), name.clone());
            return Ok(());
        }
        let menu = self.menus.get_mut(name).ok_or("menu vanished")?;
        match line.chars().next() {
            Some('*') => {}
            Some('-') => {
                if let Some(last) = menu.entries.last_mut() {
                    last.separator_after = true;
                }
            }
            Some('"') => menu.entries.push(parse_entry(line)?),
            _ => return Err(format!("unexpected {line:?}")),
        }
        Ok(())
    }
}

fn preprocess(
    directive: &str,
    defined: &HashSet<&str>,
    conds: &mut Vec<Cond>,
) -> Result<(), String> {
    let (word, rest) = directive
        .split_once(char::is_whitespace)
        .unwrap_or((directive, ""));
    let any_defined = || {
        rest.split_whitespace()
            .filter(|s| *s != "|")
            .any(|s| defined.contains(s))
    };
    match word {
        "ifdef" => conds.push(Cond {
            taken: any_defined(),
            in_else: false,
        }),
        "ifndef" => conds.push(Cond {
            taken: !any_defined(),
            in_else: false,
        }),
        "else" => match conds.last_mut() {
            Some(c) if !c.in_else => {
                *c = Cond {
                    taken: !c.taken,
                    in_else: true,
                }
            }
            _ => return Err("#else without #ifdef".into()),
        },
        "endif" => {
            conds.pop().ok_or("#endif without #ifdef")?;
        }
        _ => {}
    }
    Ok(())
}

fn parse_entry(line: &str) -> Result<Entry, String> {
    let close = line[1..].find('"').ok_or("unterminated label")? + 1;
    let label = line[1..close].to_string();
    let rest = &line[close + 1..];
    let (command, submenu) = match submenu_split(rest) {
        Some(at) => (&rest[..at], Some(parse_submenu(rest[at + 1..].trim())?)),
        None => (rest, None),
    };
    let command = match command.trim() {
        "" => None,
        src => Some(command::parse(src).map_err(|e| format!("{src}: {e}"))?),
    };
    Ok(Entry {
        label,
        command,
        submenu,
        separator_after: false,
    })
}

fn submenu_split(rest: &str) -> Option<usize> {
    let mut quoted = false;
    let mut found = None;
    for (i, c) in rest.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '>' if !quoted => found = Some(i),
            _ => {}
        }
    }
    found
}

fn parse_submenu(target: &str) -> Result<Submenu, String> {
    match target.strip_prefix('.') {
        Some(name) if !name.is_empty() => Ok(Submenu::Menu(name.into())),
        None if !target.is_empty() => Ok(Submenu::Dynamic(target.into())),
        _ => Err("empty submenu after '>'".into()),
    }
}

fn unquote(s: &str) -> Option<String> {
    s.strip_prefix('"')?.strip_suffix('"').map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"#rstext-main-menus
| window menu
.Text.Window "Text"
	"File..."	SAVE > .File
	*	"\Ssave the file."
	"Mode"		> MODELIST
	-
#ifdef Devel
	"Program"	> .Program
#else
	"Quit"		QUIT
#endif
#ifdef | Email Devel
	"Email"		> .Email
#endif

.File "File"
=Options.File
	"Save"		QUICKSAVE > SAVE
	"Filter"	FILTERSEL "sed -f ZF:a>b"
"#;

    fn labels(set: &MenuSet, name: &str) -> Vec<String> {
        let menu = set.get(name).expect("menu exists");
        menu.entries.iter().map(|e| e.label.clone()).collect()
    }

    #[test]
    fn preprocessor_selects_entries() {
        let cases: [(&[&str], &[&str]); 3] = [
            (&[], &["File...", "Mode", "Quit"]),
            (&["Devel"], &["File...", "Mode", "Program", "Email"]),
            (&["Email"], &["File...", "Mode", "Quit", "Email"]),
        ];
        for (defines, want) in cases {
            let set = MenuSet::parse(SRC, defines).expect("source parses");
            assert_eq!(labels(&set, "Text.Window"), want, "defines {defines:?}");
        }
    }

    #[test]
    fn entries_carry_command_and_submenu() {
        let set = MenuSet::parse(SRC, &[]).expect("source parses");
        let entry = |menu: &str, i: usize| set.get(menu).expect("menu exists").entries[i].clone();
        let cases = [
            (
                entry("Text.Window", 0),
                Some("SAVE"),
                Some(Submenu::Menu("File".into())),
                false,
            ),
            (
                entry("Text.Window", 1),
                None,
                Some(Submenu::Dynamic("MODELIST".into())),
                true,
            ),
            (
                entry("File", 0),
                Some("QUICKSAVE"),
                Some(Submenu::Dynamic("SAVE".into())),
                false,
            ),
            (
                entry("File", 1),
                Some("FILTERSEL \"sed -f ZF:a>b\""),
                None,
                false,
            ),
        ];
        for (e, command, submenu, sep) in cases {
            assert_eq!(
                (
                    e.command.as_deref().map(command::render).as_deref(),
                    e.submenu,
                    e.separator_after,
                ),
                (command, submenu, sep),
                "{}",
                e.label
            );
        }
    }

    #[test]
    fn aliases_resolve() {
        let set = MenuSet::parse(SRC, &[]).expect("source parses");
        assert_eq!(
            set.get("Options.File").map(|m| m.title.as_str()),
            Some("File")
        );
        assert!(set.get("Nope").is_none());
    }

    #[test]
    fn reports_line_of_error() {
        let cases = [
            ("\t\"Orphan\"\tQUIT\n", 1, "before any menu header"),
            (".M \"M\"\n\t\"Open\tQUIT\n", 2, "unterminated label"),
            (".M \"M\"\n\tbogus\n", 2, "unexpected"),
            ("#endif\n", 1, "without #ifdef"),
            ("#ifdef A\n.M \"M\"\n", 2, "missing #endif"),
            (".M \"M\"\n\t\"X\" >\n", 2, "empty submenu"),
            (".M \"M\"\n\t\"X\"\tFIND \"open\n", 2, "FIND \"open"),
        ];
        for (src, line, msg) in cases {
            let err = MenuSet::parse(src, &[]).expect_err("must be rejected");
            assert_eq!(err.line, line, "{src:?}: {err}");
            assert!(err.msg.contains(msg), "{src:?}: {err}");
        }
    }
}
