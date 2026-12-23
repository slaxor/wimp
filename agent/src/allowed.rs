// SPDX-License-Identifier: GPL-3.0-only
//! What the user allowed: a file with a line `<page> <program>` each,
//! read every time, so that a line taken out counts at once.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;

/// The file.
#[derive(Clone, Debug)]
pub struct Allowed(PathBuf);

impl Allowed {
    /// The permissions kept at `path`; there need not be any yet.
    pub fn at(path: PathBuf) -> Allowed {
        Allowed(path)
    }

    /// Each page with a program it may run.
    pub fn list(&self) -> io::Result<Vec<(String, String)>> {
        let text = match fs::read_to_string(&self.0) {
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            read => read?,
        };
        let pairs = text.lines().filter_map(|line| line.trim().split_once(' '));
        Ok(pairs
            .map(|(page, program)| (page.into(), program.into()))
            .collect())
    }

    /// Whether `page` may run `program`.
    pub fn has(&self, page: &str, program: &str) -> io::Result<bool> {
        let list = self.list()?;
        Ok(list
            .iter()
            .any(|(a, b)| (a.as_str(), b.as_str()) == (page, program)))
    }

    /// Lets `page` run `program` from now on.
    pub fn add(&self, page: &str, program: &str) -> io::Result<()> {
        if self.has(page, program)? {
            return Ok(());
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&self.0)?;
        writeln!(file, "{page} {program}")
    }

    /// Takes everything back.
    pub fn clear(&self) -> io::Result<()> {
        match fs::remove_file(&self.0) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_may_what_was_allowed_and_nothing_else() {
        let name = format!("wimp-agent-allowed-{}", std::process::id());
        let allowed = Allowed::at(std::env::temp_dir().join(name));
        let page = "https://a.example";
        assert_eq!(allowed.list().expect("no file is no permission"), []);
        for _ in 0..2 {
            allowed.add(page, "lilypond").expect("written");
        }
        let cases = [
            (page, "lilypond", true),
            (page, "nmap", false),
            ("https://a.example.evil.example", "lilypond", false),
            ("http://a.example", "lilypond", false),
        ];
        for (page, program, want) in cases {
            let has = allowed.has(page, program).expect("readable");
            assert_eq!(has, want, "{page} {program}");
        }
        assert_eq!(allowed.list().expect("readable").len(), 1);
        allowed.clear().expect("removed");
        assert!(!allowed.has(page, "lilypond").expect("readable"));
        allowed.clear().expect("nothing left to remove");
    }
}
