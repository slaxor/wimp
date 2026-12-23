// SPDX-License-Identifier: GPL-3.0-only
//! RISC OS filetypes on other filesystems, kept as a `,xxx` suffix on the
//! name the way HostFS, NFS and unzip on RISC OS do: `logo,aff` is a
//! DrawFile (&AFF). Like RISC OS, applications show names without it
//! ([`shown`]) and keep it when a file is renamed ([`renamed`]).
//!
//! ```
//! use std::path::Path;
//! use wimp::filetype;
//!
//! assert_eq!(filetype::of(Path::new("logo,aff")), Some(0xaff));
//! assert_eq!(filetype::of(Path::new("logo.svg")), None);
//! assert_eq!(filetype::with(Path::new("logo"), 0xaff), Path::new("logo,aff"));
//! assert_eq!(filetype::with(Path::new("logo,fff"), 0xaff), Path::new("logo,aff"));
//! assert_eq!(filetype::shown("logo,aff"), "logo");
//! assert_eq!(filetype::shown_path(Path::new("/home/logo,aff")), "/home/logo");
//! assert_eq!(filetype::renamed("logo,aff", "plan"), "plan,aff");
//! assert_eq!(filetype::name(0xaff), "DrawFile");
//! assert_eq!(filetype::parse("&aff"), Some(0xaff));
//! ```

use std::path::{Path, PathBuf};

/// Text, what a file without a type counts as.
pub const TEXT: u16 = 0xfff;

/// Filetypes by their RISC OS names, the ones offered first.
pub const KNOWN: &[(u16, &str)] = &[
    (TEXT, "Text"),
    (0xaff, "DrawFile"),
    (0x810, "DrawLibrary"),
    (0xffd, "Data"),
    (0xfeb, "Obey"),
    (0xff9, "Sprite"),
    (0xc85, "JPEG"),
    (0xb60, "PNG"),
    (0xaad, "SVG"),
    (0xadf, "PDF"),
    (0xfaf, "HTML"),
    (0xdfe, "CSV"),
];

/// The filetype in `path`'s `,xxx` suffix.
pub fn of(path: &Path) -> Option<u16> {
    let (_, suffix) = split(path)?;
    u16::from_str_radix(suffix, 16).ok()
}

/// `path` with its `,xxx` suffix set to `filetype`, added if missing.
pub fn with(path: &Path, filetype: u16) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = split(path).map_or(name.as_str(), |(stem, _)| stem);
    path.with_file_name(format!("{stem},{filetype:03x}"))
}

/// What kind of file `name` is: its filetype as three lower-case hex
/// digits, else its extension in lower case, else Text (`fff`).
pub fn kind(name: &str) -> String {
    let path = Path::new(name);
    match of(path) {
        Some(t) => format!("{t:03x}"),
        None => path.extension().map_or_else(
            || format!("{TEXT:03x}"),
            |e| e.to_string_lossy().to_lowercase(),
        ),
    }
}

/// A kind of file, for a file picker to list only those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A RISC OS filetype; Text takes in files with neither a type nor
    /// an extension.
    Type(u16),
    /// An extension, in lower case, of a file without a filetype.
    Extension(&'static str),
}

impl Kind {
    /// Whether the file `name` is of this kind.
    pub fn matches(self, name: &str) -> bool {
        match self {
            Kind::Type(t) => kind(name) == format!("{t:03x}"),
            Kind::Extension(e) => of(Path::new(name)).is_none() && kind(name) == e,
        }
    }
}

/// `name` as shown: without its `,xxx` suffix.
pub fn shown(name: &str) -> &str {
    split_name(name).map_or(name, |(stem, _)| stem)
}

/// `path` as shown, in a window's title say: its name without its type.
pub fn shown_path(path: &Path) -> String {
    match path.file_name().and_then(|n| n.to_str()) {
        Some(name) => path.with_file_name(shown(name)).display().to_string(),
        None => path.display().to_string(),
    }
}

/// `new`, a name as shown, as a file renamed from `old` is called: with
/// `old`'s type, unless `new` names one itself.
pub fn renamed(old: &str, new: &str) -> String {
    match (split_name(new), split_name(old)) {
        (None, Some((_, suffix))) => format!("{new},{suffix}"),
        _ => new.to_owned(),
    }
}

/// `filetype`'s RISC OS name, else `&xxx`.
pub fn name(filetype: u16) -> String {
    KNOWN
        .iter()
        .find(|(t, _)| *t == filetype)
        .map_or_else(|| format!("&{filetype:03X}"), |(_, n)| (*n).to_owned())
}

/// A filetype as typed: a name from [`KNOWN`] in any case, or up to
/// three hex digits, `&` before them or not.
pub fn parse(text: &str) -> Option<u16> {
    let text = text.trim();
    if let Some((t, _)) = KNOWN.iter().find(|(_, n)| n.eq_ignore_ascii_case(text)) {
        return Some(*t);
    }
    let hex = text.strip_prefix('&').unwrap_or(text);
    let ok = (1..=3).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then(|| u16::from_str_radix(hex, 16).ok()).flatten()
}

fn split(path: &Path) -> Option<(&str, &str)> {
    split_name(path.file_name()?.to_str()?)
}

fn split_name(name: &str) -> Option<(&str, &str)> {
    let (stem, suffix) = name.rsplit_once(',')?;
    let hex = suffix.len() == 3 && suffix.bytes().all(|b| b.is_ascii_hexdigit());
    (hex && !stem.is_empty()).then_some((stem, suffix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes() {
        let cases = [
            ("logo,aff", Some(0xAFF), "logo,aff"),
            ("dir/logo,AFF", Some(0xAFF), "dir/logo,aff"),
            ("notes,fff", Some(0xFFF), "notes,aff"),
            ("logo", None, "logo,aff"),
            ("a,b,aff", Some(0xAFF), "a,b,aff"),
            ("logo.svg", None, "logo.svg,aff"),
            ("x,zzz", None, "x,zzz,aff"),
            (",aff", None, ",aff,aff"),
        ];
        for (name, want_type, want_path) in cases {
            let path = Path::new(name);
            assert_eq!(of(path), want_type, "{name}");
            assert_eq!(with(path, 0xAFF), PathBuf::from(want_path), "{name}");
        }
    }

    #[test]
    fn files_are_of_kinds() {
        let cases = [
            ("logo,aff", "aff", Kind::Type(0xaff), true),
            ("logo,AFF", "aff", Kind::Type(0xaff), true),
            ("logo,fff", "fff", Kind::Type(0xaff), false),
            ("notes", "fff", Kind::Type(TEXT), true),
            ("ode.ly", "ly", Kind::Extension("ly"), true),
            ("ODE.LY", "ly", Kind::Extension("ly"), true),
            ("ode.ly,fff", "fff", Kind::Extension("ly"), false),
            ("ode.ly,fff", "fff", Kind::Type(TEXT), true),
        ];
        for (name, want, of_kind, matches) in cases {
            assert_eq!(kind(name), want, "{name}");
            assert_eq!(of_kind.matches(name), matches, "{name} as {of_kind:?}");
        }
    }

    #[test]
    fn names_are_shown_without_their_type() {
        let cases = [
            ("logo,aff", "logo"),
            ("logo", "logo"),
            ("a,b,fff", "a,b"),
            ("price,12", "price,12"),
            ("note,xyz", "note,xyz"),
            (",fff", ",fff"),
        ];
        for (name, want) in cases {
            assert_eq!(shown(name), want, "{name}");
        }
    }

    #[test]
    fn renamed_files_keep_their_type_unless_given_one() {
        let cases = [
            ("logo,aff", "plan", "plan,aff"),
            ("logo,aff", "plan,fff", "plan,fff"),
            ("notes", "todo", "todo"),
            ("ode.ly", "hymn.ly", "hymn.ly"),
        ];
        for (old, new, want) in cases {
            assert_eq!(renamed(old, new), want, "{old} -> {new}");
        }
    }

    #[test]
    fn types_are_named_and_read_back() {
        let cases = [
            ("Text", Some(0xfff)),
            ("drawfile", Some(0xaff)),
            ("&aff", Some(0xaff)),
            ("AFF", Some(0xaff)),
            ("&1", Some(0x001)),
            ("&1234", None),
            ("Nonsense", None),
            ("", None),
        ];
        for (text, want) in cases {
            assert_eq!(parse(text), want, "{text:?}");
        }
        assert_eq!((name(0xfff), name(0x123)), ("Text".into(), "&123".into()));
    }
}
