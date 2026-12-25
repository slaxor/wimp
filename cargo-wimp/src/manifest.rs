// SPDX-License-Identifier: GPL-3.0-only
//! `manifest.json` in a bundle: what a desk needs to know of an app
//! before it runs it. See docs/apps.md.

use serde::{Deserialize, Serialize};

use crate::release_env::ReleaseEnv;

/// An app, as a desk lists it and asks about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// `[a-z][a-z0-9-]*`, unique on a desk.
    pub name: String,
    /// What the Apps window shows.
    pub title: String,
    pub version: String,
    pub description: String,
    /// Filetypes (`&aff`) and extensions (`.json`) it opens.
    pub opens: Vec<String>,
    /// What it asks for: `files`, `agent`, `network:<host>`.
    pub wants: Vec<String>,
}

impl Manifest {
    /// The manifest from an application's `release.env` and the version
    /// it is built as.
    pub fn from_release_env(env: &ReleaseEnv, version: &str) -> Result<Manifest, String> {
        let name = env.require("app")?;
        let manifest = Manifest {
            title: env.get("title").unwrap_or_else(|| name.clone()),
            name,
            version: version.to_owned(),
            description: env.get("description").unwrap_or_default(),
            opens: env.list("opens"),
            wants: env.list("wants"),
        };
        manifest.check()?;
        Ok(manifest)
    }

    /// Whether a desk can take it: every problem, one per line.
    pub fn check(&self) -> Result<(), String> {
        let mut problems = Vec::new();
        if !is_name(&self.name) {
            problems.push(format!(
                "name {:?}: lower-case letters, digits and -, a letter first",
                self.name
            ));
        }
        if self.title.trim().is_empty() {
            problems.push("title: empty".to_owned());
        }
        if self.version.trim().is_empty() {
            problems.push("version: empty".to_owned());
        }
        for opens in self.opens.iter().filter(|o| !is_opened(o)) {
            problems.push(format!(
                "opens {opens:?}: a filetype like &aff or an extension like .json"
            ));
        }
        for wants in self.wants.iter().filter(|w| !is_wanted(w)) {
            problems.push(format!("wants {wants:?}: files, agent or network:<host>"));
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("\n"))
        }
    }
}

fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_opened(opens: &str) -> bool {
    if let Some(hex) = opens.strip_prefix('&') {
        return hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    opens
        .strip_prefix('.')
        .is_some_and(|ext| !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn is_wanted(wants: &str) -> bool {
    match wants.strip_prefix("network:") {
        Some(host) => {
            !host.is_empty()
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        }
        None => matches!(wants, "files" | "agent"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        Manifest {
            name: "rsjson".into(),
            title: "rsjson".into(),
            version: "0.1.0".into(),
            description: String::new(),
            opens: vec![".json".into()],
            wants: vec!["files".into()],
        }
    }

    #[test]
    fn from_release_env() {
        let env = ReleaseEnv::parse(
            "app=rsjson\ndescription=\"JSON\"\nopens=(.json &a9e)\nwants=(files)\n",
        )
        .expect("valid");
        let want = Manifest {
            description: "JSON".into(),
            opens: vec![".json".into(), "&a9e".into()],
            ..manifest()
        };
        assert_eq!(Manifest::from_release_env(&env, "0.1.0"), Ok(want));
    }

    #[test]
    fn what_a_desk_refuses() {
        type Change = fn(&mut Manifest);
        let cases: [(&str, Change, &str); 7] = [
            (
                "upper case",
                |m| m.name = "RsJson".into(),
                "name \"RsJson\": lower-case letters, digits and -, a letter first",
            ),
            (
                "a digit first",
                |m| m.name = "2json".into(),
                "name \"2json\": lower-case letters, digits and -, a letter first",
            ),
            ("no title", |m| m.title = " ".into(), "title: empty"),
            (
                "a filetype too long",
                |m| m.opens = vec!["&a9e0".into()],
                "opens \"&a9e0\": a filetype like &aff or an extension like .json",
            ),
            (
                "a bare extension",
                |m| m.opens = vec!["json".into()],
                "opens \"json\": a filetype like &aff or an extension like .json",
            ),
            (
                "an unknown want",
                |m| m.wants = vec!["camera".into()],
                "wants \"camera\": files, agent or network:<host>",
            ),
            (
                "a path in a host",
                |m| m.wants = vec!["network:a.example/x".into()],
                "wants \"network:a.example/x\": files, agent or network:<host>",
            ),
        ];
        for (name, change, want) in cases {
            let mut m = manifest();
            change(&mut m);
            assert_eq!(m.check(), Err(want.to_owned()), "{name}");
        }
    }

    #[test]
    fn what_a_desk_takes() {
        type Change = fn(&mut Manifest);
        let cases: [(&str, Change); 4] = [
            ("as is", |_| {}),
            ("dashes and digits", |m| m.name = "json-view2".into()),
            ("nothing wanted", |m| m.wants.clear()),
            ("agent and a host", |m| {
                m.wants = vec!["agent".into(), "network:api.example.org:8443".into()]
            }),
        ];
        for (name, change) in cases {
            let mut m = manifest();
            change(&mut m);
            assert_eq!(m.check(), Ok(()), "{name}");
        }
    }
}
