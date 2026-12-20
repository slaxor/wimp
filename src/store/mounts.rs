// SPDX-License-Identifier: GPL-3.0-only
//! The mount table: which top-level directories of the browser's store
//! are S3 buckets, or parts of one, instead of local storage. One
//! section per mount, named after its directory:
//!
//! ```text
//! # /shared: all of the bucket
//! [shared]
//! type = s3
//! endpoint = https://objs.example.org
//! bucket = shared
//! region = garage
//! access_key = GK31c2f218a2e44f485b94239e
//! secret_key = b892c0665f0ada8a4755dae98baa3b133590e11dae3bcc1f
//!
//! # /projects: what is under projects/ in the same bucket, which
//! # guests of a shared session may read
//! [projects]
//! type = s3
//! share = ro
//! endpoint = https://objs.example.org
//! bucket = shared
//! prefix = projects
//! access_key = GK31c2f218a2e44f485b94239e
//! secret_key = b892c0665f0ada8a4755dae98baa3b133590e11dae3bcc1f
//! ```
//!
//! A `#` at the start of a line or after a space starts a comment.
//! `/home` is always local storage and cannot be a mount. `share` says
//! what guests of a shared session may do in a mount: `none` (the
//! default), `ro`, `wo` or `rw` (see [`Mode`]).

use std::path::{Component, Path};

use super::s3::Shared;
use crate::share::Mode;

/// The directory that stays local storage.
pub const HOME: &str = "home";

/// A top-level directory backed by a bucket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    /// The directory's name, e.g. `shared` for `/shared`.
    pub name: String,
    /// The bucket, where in it the mount starts, and the key that may
    /// use it.
    pub space: Shared,
    /// What guests of a shared session may do in it.
    pub share: Mode,
}

/// Every mount, in the order of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mounts(pub Vec<Mount>);

/// A section being read: its name, where it started, its settings.
struct Section {
    name: String,
    line: usize,
    kind: Option<String>,
    space: Shared,
    share: Mode,
}

impl Mounts {
    /// The table in `text`, or every problem found, with its line.
    pub fn parse(text: &str) -> Result<Mounts, Vec<String>> {
        let mut mounts = Mounts::default();
        let mut problems = Vec::new();
        let mut section: Option<Section> = None;
        for (n, raw) in text.lines().enumerate() {
            let line = without_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                if let Some(done) = section.take() {
                    mounts.finish(done, &mut problems);
                }
                section = Some(Section {
                    name: name.trim().to_owned(),
                    line: n + 1,
                    kind: None,
                    space: Shared::default(),
                    share: Mode::None,
                });
                continue;
            }
            match (line.split_once('='), section.as_mut()) {
                (Some((name, value)), Some(section)) => {
                    if let Err(problem) = section.set(name.trim(), value.trim()) {
                        problems.push(format!("line {}: {problem}", n + 1));
                    }
                }
                (Some(_), None) => {
                    problems.push(format!("line {}: a setting before any [mount]", n + 1));
                }
                (None, _) => {
                    problems.push(format!("line {}: neither [mount] nor name = value", n + 1))
                }
            }
        }
        if let Some(done) = section {
            mounts.finish(done, &mut problems);
        }
        if problems.is_empty() {
            Ok(mounts)
        } else {
            Err(problems)
        }
    }

    /// The table as [`Mounts::parse`] reads it.
    pub fn to_text(&self) -> String {
        self.0
            .iter()
            .map(|Mount { name, space, share }| {
                let mut text = format!("[{name}]\ntype = s3\n");
                if *share != Mode::None {
                    text += &format!("share = {}\n", share.name());
                }
                text += &format!("endpoint = {}\nbucket = {}\n", space.endpoint, space.bucket);
                if !space.prefix.is_empty() {
                    text += &format!("prefix = {}\n", space.prefix);
                }
                if !space.region.is_empty() {
                    text += &format!("region = {}\n", space.region);
                }
                text + &format!(
                    "access_key = {}\nsecret_key = {}\n",
                    space.access_key, space.secret_key
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The table of the settings kept before there were mounts: that
    /// shared space as `/shared`.
    pub fn from_shared(space: Shared) -> Mounts {
        Mounts(vec![Mount {
            name: "shared".into(),
            space,
            share: Mode::None,
        }])
    }

    /// The mount `path` is in and the key of `path` in it, `""` for the
    /// mount itself.
    pub fn at(&self, path: &Path) -> Option<(&Mount, String)> {
        let mut parts = path.components();
        if parts.next() != Some(Component::RootDir) {
            return None;
        }
        let Some(Component::Normal(name)) = parts.next() else {
            return None;
        };
        let mount = self.get(name.to_str()?)?;
        Some((mount, parts.as_path().to_string_lossy().into_owned()))
    }

    /// The mount `name`.
    pub fn get(&self, name: &str) -> Option<&Mount> {
        self.0.iter().find(|m| m.name == name)
    }

    /// Adds `mount`, or replaces the one of its name in its place.
    pub fn set(&mut self, mount: Mount) {
        match self.0.iter_mut().find(|m| m.name == mount.name) {
            Some(old) => *old = mount,
            None => self.0.push(mount),
        }
    }

    /// Takes the mount `name` away; whether there was one.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|m| m.name != name);
        self.0.len() != before
    }

    /// The mounts' directory names.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|m| m.name.as_str())
    }

    fn finish(&mut self, section: Section, problems: &mut Vec<String>) {
        let Section {
            name,
            line,
            kind,
            space,
            share,
        } = section;
        let at = format!("line {line}: [{name}]");
        if let Err(problem) = valid_name(&name) {
            problems.push(format!("{at}: {problem}"));
        } else if self.get(&name).is_some() {
            problems.push(format!("{at}: a second mount of that name"));
        }
        if kind.is_none() {
            problems.push(format!("{at}: no type"));
        }
        let missing: Vec<&str> = [
            ("endpoint", &space.endpoint),
            ("bucket", &space.bucket),
            ("access_key", &space.access_key),
            ("secret_key", &space.secret_key),
        ]
        .into_iter()
        .filter(|(_, value)| value.is_empty())
        .map(|(setting, _)| setting)
        .collect();
        if !missing.is_empty() {
            problems.push(format!("{at}: no {}", missing.join(", ")));
        }
        self.0.push(Mount { name, space, share });
    }
}

impl Section {
    fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        let space = &mut self.space;
        let field = match name {
            "type" if value == "s3" => {
                self.kind = Some(value.to_owned());
                return Ok(());
            }
            "type" => return Err(format!("type {value}: only s3 is known")),
            "share" => {
                self.share = Mode::parse(value)
                    .ok_or_else(|| format!("share {value}: none, ro, wo or rw"))?;
                return Ok(());
            }
            "endpoint" => &mut space.endpoint,
            "bucket" => &mut space.bucket,
            "prefix" => &mut space.prefix,
            "region" => &mut space.region,
            "access_key" => &mut space.access_key,
            "secret_key" => &mut space.secret_key,
            _ => return Err(format!("unknown setting {name}")),
        };
        *field = if name == "prefix" {
            value.trim_matches('/').to_owned()
        } else {
            value.to_owned()
        };
        Ok(())
    }
}

/// `line` up to its comment: a `#` at the start or after a space or tab.
fn without_comment(line: &str) -> &str {
    let mut before = ' ';
    for (at, c) in line.char_indices() {
        if c == '#' && before.is_whitespace() {
            return &line[..at];
        }
        before = c;
    }
    line
}

/// Whether `name` can be a top-level directory of its own.
pub(crate) fn valid_name(name: &str) -> Result<(), &'static str> {
    match name {
        "" => Err("no name"),
        HOME => Err("home stays local storage"),
        "." | ".." => Err("not a directory name"),
        _ if name.contains('/') => Err("a name without /"),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space(bucket: &str, prefix: &str) -> Shared {
        Shared {
            endpoint: "https://objs.example.org".into(),
            bucket: bucket.into(),
            prefix: prefix.into(),
            region: String::new(),
            access_key: "GK1".into(),
            secret_key: "s3cr3t".into(),
        }
    }

    fn mount(name: &str, bucket: &str, prefix: &str) -> Mount {
        Mount {
            name: name.into(),
            space: space(bucket, prefix),
            share: Mode::None,
        }
    }

    const TWO: &str = "\
# the whole bucket
[shared]
type = s3
endpoint = https://objs.example.org
bucket = shared
access_key = GK1
secret_key = s3cr3t

[projects]
type = s3
share = ro
endpoint = https://objs.example.org
bucket = shared
prefix = /projects/
access_key = GK1
secret_key = s3cr3t
";

    #[test]
    fn tables_read_back_what_they_write() {
        let want = Mounts(vec![
            mount("shared", "shared", ""),
            Mount {
                share: Mode::Read,
                ..mount("projects", "shared", "projects")
            },
        ]);
        assert_eq!(Mounts::parse(TWO), Ok(want.clone()));
        assert_eq!(Mounts::parse(&want.to_text()), Ok(want));
        assert_eq!(Mounts::parse(""), Ok(Mounts::default()));
    }

    #[test]
    fn problems_name_their_line() {
        let cases = [
            ("bucket = b\n", vec!["line 1: a setting before any [mount]"]),
            (
                "[x]\ntype = s3\nendpoint\n",
                vec![
                    "line 3: neither [mount] nor name = value",
                    "line 1: [x]: no endpoint, bucket, access_key, secret_key",
                ],
            ),
            (
                &format!("[x]\n{COMPLETE}colour = red\n"),
                vec!["line 7: unknown setting colour"],
            ),
            (
                &format!("[x]\n{COMPLETE}share = all\n"),
                vec!["line 7: share all: none, ro, wo or rw"],
            ),
            (
                "[x]\ntype = webdav\nendpoint = e\nbucket = b\naccess_key = k\nsecret_key = s\n",
                vec![
                    "line 2: type webdav: only s3 is known",
                    "line 1: [x]: no type",
                ],
            ),
            (
                &format!("[home]\n{COMPLETE}"),
                vec!["line 1: [home]: home stays local storage"],
            ),
            (
                &format!("[a/b]\n{COMPLETE}"),
                vec!["line 1: [a/b]: a name without /"],
            ),
            (
                &format!("[x]\n{COMPLETE}[x]\n{COMPLETE}"),
                vec!["line 7: [x]: a second mount of that name"],
            ),
        ];
        for (text, want) in cases {
            assert_eq!(
                Mounts::parse(text),
                Err(want.iter().map(|w| w.to_string()).collect()),
                "{text}"
            );
        }
    }

    #[test]
    fn comments_end_lines_where_a_hash_follows_a_space() {
        let cases = [
            ("share = rw", "share = rw"),
            ("share = rw  # ro, wo, rw", "share = rw  "),
            ("share = rw\t# tab", "share = rw\t"),
            ("# all of it", ""),
            ("  # indented", "  "),
            (
                "endpoint = https://objs.example.org/#frag",
                "endpoint = https://objs.example.org/#frag",
            ),
            ("secret_key = ab#cd", "secret_key = ab#cd"),
        ];
        for (line, want) in cases {
            assert_eq!(without_comment(line), want, "{line}");
        }
        let text = format!("[x]  # mine\nshare = rw  # none, ro, wo, rw\n{COMPLETE}");
        let mounts = Mounts::parse(&text).expect("comments are no settings");
        assert_eq!(mounts.get("x").map(|m| m.share), Some(Mode::ReadWrite));
    }

    const COMPLETE: &str = "type = s3\nendpoint = e\nbucket = b\naccess_key = k\nsecret_key = s\n";

    #[test]
    fn paths_find_their_mount_and_key() {
        let mounts = Mounts(vec![
            mount("shared", "shared", ""),
            mount("projects", "shared", "projects"),
        ]);
        let cases = [
            ("/shared", Some(("shared", ""))),
            ("/shared/noten/ode,ly", Some(("shared", "noten/ode,ly"))),
            ("/projects/a", Some(("projects", "a"))),
            ("/home/a", None),
            ("/", None),
            ("shared/a", None),
            ("/sharedx/a", None),
        ];
        for (path, want) in cases {
            let found = mounts.at(Path::new(path));
            let found = found
                .as_ref()
                .map(|(m, key)| (m.name.as_str(), key.as_str()));
            assert_eq!(found, want, "{path}");
        }
    }

    #[test]
    fn mounts_are_set_in_place_and_removed() {
        let mut mounts = Mounts::from_shared(space("shared", ""));
        mounts.set(mount("projects", "shared", "projects"));
        mounts.set(mount("shared", "other", ""));
        assert_eq!(mounts.names().collect::<Vec<_>>(), ["shared", "projects"]);
        assert_eq!(
            mounts.get("shared").map(|m| m.space.bucket.as_str()),
            Some("other")
        );
        assert!(mounts.remove("shared"));
        assert!(!mounts.remove("shared"));
        assert_eq!(mounts.names().collect::<Vec<_>>(), ["projects"]);
    }
}
