// SPDX-License-Identifier: GPL-3.0-only
//! `packaging/release.env`, the file wimp's release scripts source: what
//! an application is called and which package builds it. Shell
//! assignments only, as those scripts write them: `name=value`,
//! `name="value"`, `name=(one two)`; comments start with `#`.

use std::collections::BTreeMap;

/// The assignments, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReleaseEnv {
    values: BTreeMap<String, Vec<String>>,
}

impl ReleaseEnv {
    /// The assignments in `text`; a line that is no assignment is an
    /// error naming it.
    pub fn parse(text: &str) -> Result<ReleaseEnv, String> {
        let mut values = BTreeMap::new();
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (name, value) = line
                .split_once('=')
                .filter(|(name, _)| is_name(name))
                .ok_or_else(|| format!("release.env:{}: not name=value: {line}", number + 1))?;
            values.insert(name.to_owned(), words(value));
        }
        Ok(ReleaseEnv { values })
    }

    /// The value of `name`; an array's words joined by spaces.
    pub fn get(&self, name: &str) -> Option<String> {
        self.values.get(name).map(|words| words.join(" "))
    }

    /// The words of `name`, none when it is not set.
    pub fn list(&self, name: &str) -> Vec<String> {
        self.values.get(name).cloned().unwrap_or_default()
    }

    /// The value of `name`, which has to be there.
    pub fn require(&self, name: &str) -> Result<String, String> {
        self.get(name)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("release.env: {name}= is missing"))
    }
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A value's words: an array's elements, or the one value without its
/// quotes.
fn words(value: &str) -> Vec<String> {
    let value = value.split(" #").next().unwrap_or(value).trim();
    match value.strip_prefix('(').and_then(|v| v.strip_suffix(')')) {
        Some(array) => array.split_whitespace().map(unquoted).collect(),
        None => vec![unquoted(value)],
    }
}

fn unquoted(word: &str) -> String {
    let quoted = |q: char| word.len() >= 2 && word.starts_with(q) && word.ends_with(q);
    if quoted('"') || quoted('\'') {
        word[1..word.len() - 1].to_owned()
    } else {
        word.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RSJSON: &str = r#"# shellcheck shell=bash
# shellcheck disable=SC2034 # read by the script that sources it
app=rsjson
package=rsjson-gui
description="A viewer for JSON files: a tree to open and close"
docs=(README.md LICENSE.spleen)
opens=(.json) # what rsfiler hands over
wants=()
"#;

    #[test]
    fn values_and_arrays() {
        let env = ReleaseEnv::parse(RSJSON).expect("valid");
        let cases = [
            ("app", Some("rsjson")),
            (
                "description",
                Some("A viewer for JSON files: a tree to open and close"),
            ),
            ("docs", Some("README.md LICENSE.spleen")),
            ("opens", Some(".json")),
            ("wants", Some("")),
            ("title", None),
        ];
        for (name, want) in cases {
            assert_eq!(env.get(name).as_deref(), want, "{name}");
        }
        assert_eq!(env.list("docs"), ["README.md", "LICENSE.spleen"]);
        assert_eq!(env.list("title"), Vec::<String>::new());
    }

    #[test]
    fn required_values() {
        let env = ReleaseEnv::parse("app=rsjson\nwants=()\n").expect("valid");
        let cases = [
            ("app", Ok("rsjson".to_owned())),
            (
                "package",
                Err("release.env: package= is missing".to_owned()),
            ),
            ("wants", Err("release.env: wants= is missing".to_owned())),
        ];
        for (name, want) in cases {
            assert_eq!(env.require(name), want, "{name}");
        }
    }

    #[test]
    fn other_lines_are_errors() {
        let cases = [
            (
                "app=a\nexport x\n",
                "release.env:2: not name=value: export x",
            ),
            ("=value\n", "release.env:1: not name=value: =value"),
            ("my-app=x\n", "release.env:1: not name=value: my-app=x"),
        ];
        for (text, want) in cases {
            assert_eq!(ReleaseEnv::parse(text), Err(want.to_owned()), "{text}");
        }
    }
}
