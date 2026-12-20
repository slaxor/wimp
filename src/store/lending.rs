// SPDX-License-Identifier: GPL-3.0-only
//! What the host of a shared session lets a guest have of a directory in
//! a mount: the entries, if the mount's [`Mode`] reads, with URLs signed
//! for [`LIFETIME`] seconds that get or delete each one, and a POST form
//! that puts files there, if it writes. The guest needs no key.

use super::Entry;
use super::s3::Shared;
use super::sigv4::{self, Request, Signer};
use crate::share::{Grant, Granted, Mode, Upload};

/// How long the URLs and the form of a grant work, in seconds.
pub const LIFETIME: u32 = 300;

/// What `mode` lets a guest have of `dir`, which is `key` in `space` and
/// holds `entries`, signed at `now`, seconds since 1970.
pub fn grant(
    space: &Shared,
    mode: Mode,
    dir: &str,
    key: &str,
    entries: &[Entry],
    now: u64,
) -> Grant {
    let signing = Signing::new(space, now);
    let entries = if mode.reads() { entries } else { &[] };
    Grant {
        dir: dir.to_owned(),
        problem: String::new(),
        entries: entries
            .iter()
            .map(|entry| {
                let child = join(key, &entry.name);
                let target = if entry.dir {
                    format!("{child}/")
                } else {
                    child
                };
                Granted {
                    name: entry.name.clone(),
                    dir: entry.dir,
                    get: if entry.dir {
                        String::new()
                    } else {
                        signing.url("GET", &target)
                    },
                    delete: if mode.deletes() {
                        signing.url("DELETE", &target)
                    } else {
                        String::new()
                    },
                }
            })
            .collect(),
        upload: mode.writes().then(|| signing.upload(key)),
    }
}

/// Whether `path` is one a guest may ask for: from the top, and nothing
/// but names, no `.` or `..`. By its parts only, as `Path::is_absolute`
/// says no to every path in the browser (wasm32-unknown-unknown is
/// neither Unix nor WASI to the standard library).
#[cfg_attr(
    not(any(test, target_arch = "wasm32")),
    expect(dead_code, reason = "the browser's store lends")
)]
pub fn plain(path: &std::path::Path) -> bool {
    let mut parts = path.components();
    parts.next() == Some(std::path::Component::RootDir)
        && parts.all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// A grant of nothing, and why.
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(dead_code, reason = "the browser's store refuses")
)]
pub fn refused(dir: &str, problem: impl Into<String>) -> Grant {
    Grant {
        dir: dir.to_owned(),
        problem: problem.into(),
        ..Grant::default()
    }
}

struct Signing<'a> {
    space: &'a Shared,
    host: String,
    time: String,
    expiration: String,
}

impl<'a> Signing<'a> {
    fn new(space: &'a Shared, now: u64) -> Signing<'a> {
        Signing {
            space,
            host: host_of(&space.endpoint).to_owned(),
            time: sigv4::amz_time(now),
            expiration: sigv4::iso_time(now + u64::from(LIFETIME)),
        }
    }

    fn signer(&self) -> Signer<'a> {
        Signer {
            access_key: &self.space.access_key,
            secret_key: &self.space.secret_key,
            region: if self.space.region.is_empty() {
                "garage"
            } else {
                &self.space.region
            },
        }
    }

    /// A URL that does `method` to `key` (relative to the space).
    fn url(&self, method: &str, key: &str) -> String {
        let path = format!("/{}/{}", self.space.bucket, self.space.in_bucket(key));
        let request = Request {
            method,
            host: &self.host,
            path: &path,
            query: &[],
            body: b"",
            time: &self.time,
        };
        let query = self.signer().presigned(&request, LIFETIME);
        let pairs: Vec<(&str, &str)> = query
            .iter()
            .map(|(n, v)| (n.as_str(), v.as_str()))
            .collect();
        format!(
            "{}{}?{}",
            self.space.endpoint.trim_end_matches('/'),
            sigv4::encoded_path(&path),
            sigv4::encoded_query(&pairs)
        )
    }

    /// The form that puts files below the directory `key`.
    fn upload(&self, key: &str) -> Upload {
        let prefix = match key {
            "" => self.space.in_bucket(""),
            key => self.space.in_bucket(&format!("{key}/")),
        };
        Upload {
            url: format!(
                "{}{}",
                self.space.endpoint.trim_end_matches('/'),
                sigv4::encoded_path(&format!("/{}", self.space.bucket))
            ),
            fields: self.signer().post_fields(
                &self.time,
                &self.expiration,
                &self.space.bucket,
                &prefix,
            ),
            key: prefix,
        }
    }
}

fn join(key: &str, name: &str) -> String {
    match key {
        "" => name.to_owned(),
        key => format!("{key}/{name}"),
    }
}

/// `https://objs.example.org:3900/x` → `objs.example.org:3900`.
fn host_of(endpoint: &str) -> &str {
    let rest = endpoint
        .split_once("://")
        .map_or(endpoint, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_797_595_200;

    fn space(prefix: &str) -> Shared {
        Shared {
            endpoint: "https://objs.example.org/".into(),
            bucket: "shared".into(),
            prefix: prefix.into(),
            region: String::new(),
            access_key: "GK1".into(),
            secret_key: "s3cr3t".into(),
        }
    }

    fn entries() -> Vec<Entry> {
        vec![
            Entry {
                name: "ode,ly".into(),
                dir: false,
            },
            Entry {
                name: "alt".into(),
                dir: true,
            },
        ]
    }

    /// Method and path a URL of a grant goes to, without the signature.
    fn target(url: &str) -> &str {
        url.split_once('?').map_or(url, |(target, _)| target)
    }

    #[test]
    fn modes_decide_what_a_grant_holds() {
        let cases = [
            (Mode::Read, 2, true, false, false),
            (Mode::Write, 0, false, false, true),
            (Mode::ReadWrite, 2, true, true, true),
        ];
        for (mode, count, gets, deletes, uploads) in cases {
            let grant = grant(&space(""), mode, "/shared/noten", "noten", &entries(), NOW);
            assert_eq!(grant.entries.len(), count, "{mode:?}");
            let file = grant.entries.iter().find(|e| !e.dir);
            assert_eq!(
                file.is_some_and(|f| !f.get.is_empty()),
                gets,
                "{mode:?} get"
            );
            assert_eq!(
                grant.entries.iter().all(|e| !e.delete.is_empty()) && count > 0,
                deletes,
                "{mode:?} delete"
            );
            assert_eq!(grant.upload.is_some(), uploads, "{mode:?} upload");
            assert!(
                grant
                    .entries
                    .iter()
                    .filter(|e| e.dir)
                    .all(|e| e.get.is_empty()),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn urls_and_forms_go_below_the_prefix() {
        let cases = [
            (
                "",
                "",
                "https://objs.example.org/shared/ode%2Cly",
                "https://objs.example.org/shared/alt/",
                "",
            ),
            (
                "",
                "noten",
                "https://objs.example.org/shared/noten/ode%2Cly",
                "https://objs.example.org/shared/noten/alt/",
                "noten/",
            ),
            (
                "projects",
                "",
                "https://objs.example.org/shared/projects/ode%2Cly",
                "https://objs.example.org/shared/projects/alt/",
                "projects/",
            ),
            (
                "projects",
                "a",
                "https://objs.example.org/shared/projects/a/ode%2Cly",
                "https://objs.example.org/shared/projects/a/alt/",
                "projects/a/",
            ),
        ];
        for (prefix, key, file, marker, upload) in cases {
            let grant = grant(&space(prefix), Mode::ReadWrite, "/d", key, &entries(), NOW);
            assert_eq!(target(&grant.entries[0].get), file, "{prefix} {key}");
            assert_eq!(target(&grant.entries[0].delete), file, "{prefix} {key}");
            assert_eq!(target(&grant.entries[1].delete), marker, "{prefix} {key}");
            let form = grant.upload.expect("rw uploads");
            assert_eq!(form.url, "https://objs.example.org/shared");
            assert_eq!(form.key, upload, "{prefix} {key}");
        }
    }

    #[test]
    fn urls_carry_their_lifetime_and_no_secret() {
        let grant = grant(&space(""), Mode::ReadWrite, "/shared", "", &entries(), NOW);
        let url = &grant.entries[0].get;
        assert!(url.contains("X-Amz-Expires=300"), "{url}");
        assert!(url.contains("X-Amz-Date=20261218T120000Z"), "{url}");
        let form = grant.upload.expect("rw uploads");
        let everything = format!("{url}{form:?}");
        assert!(!everything.contains("s3cr3t"), "{everything}");
    }

    #[test]
    fn guests_ask_only_for_plain_paths() {
        let cases = [
            ("/shared", true),
            ("/shared/noten/alt", true),
            ("/", true),
            ("shared", false),
            ("/shared/../home", false),
            ("/shared/./noten", true),
            ("", false),
        ];
        for (path, want) in cases {
            assert_eq!(plain(std::path::Path::new(path)), want, "{path}");
        }
    }

    #[test]
    fn hosts_come_out_of_endpoints() {
        let cases = [
            ("https://objs.example.org", "objs.example.org"),
            ("https://objs.example.org:3900/", "objs.example.org:3900"),
            ("objs.example.org", "objs.example.org"),
        ];
        for (endpoint, want) in cases {
            assert_eq!(host_of(endpoint), want, "{endpoint}");
        }
    }
}
