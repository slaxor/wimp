// SPDX-License-Identifier: GPL-3.0-only
//! The parts of talking to an S3 server that need no network: the
//! settings of a bucket and reading S3's XML answers.

use super::Entry;

/// A bucket, where in it a space starts, and the key that may use it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shared {
    /// The server, e.g. `https://s3.example.org`.
    pub endpoint: String,
    /// The bucket holding the shared files.
    pub bucket: String,
    /// Where in the bucket the space starts, without `/` at either end:
    /// empty for all of it.
    pub prefix: String,
    /// The S3 region; Garage's default is `garage`.
    pub region: String,
    /// The key ID requests are signed with.
    pub access_key: String,
    /// The secret of that key.
    pub secret_key: String,
}

impl Shared {
    /// Settings from the `name = value` lines of `text`; `None` unless endpoint,
    /// bucket and key are all there.
    pub fn parse(text: &str) -> Option<Shared> {
        let mut shared = Shared::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let value = value.trim().to_owned();
            match name.trim() {
                "endpoint" => shared.endpoint = value,
                "bucket" => shared.bucket = value,
                "prefix" => shared.prefix = value.trim_matches('/').to_owned(),
                "region" => shared.region = value,
                "access_key" => shared.access_key = value,
                "secret_key" => shared.secret_key = value,
                _ => {}
            }
        }
        let complete = [
            &shared.endpoint,
            &shared.bucket,
            &shared.access_key,
            &shared.secret_key,
        ]
        .iter()
        .all(|v| !v.is_empty());
        complete.then_some(shared)
    }

    /// The settings as [`Shared::parse`] reads them.
    pub fn to_text(&self) -> String {
        format!(
            "endpoint = {}\nbucket = {}\nprefix = {}\nregion = {}\naccess_key = {}\nsecret_key = {}\n",
            self.endpoint, self.bucket, self.prefix, self.region, self.access_key, self.secret_key
        )
    }

    /// The bucket, and where in it the space starts: `shared/projects`.
    pub fn place(&self) -> String {
        match self.prefix.as_str() {
            "" => self.bucket.clone(),
            prefix => format!("{}/{prefix}", self.bucket),
        }
    }

    /// The bucket's name for `key`, which is relative to the space:
    /// `""` is the space itself, a key ending in `/` a directory.
    pub fn in_bucket(&self, key: &str) -> String {
        match (self.prefix.is_empty(), key.is_empty()) {
            (true, _) => key.to_owned(),
            (false, true) => format!("{}/", self.prefix),
            (false, false) => format!("{}/{key}", self.prefix),
        }
    }
}

/// The message of an S3 error answer.
pub fn message(xml: &str) -> Option<String> {
    values(xml, "Message").into_iter().next()
}

/// The entries of a ListObjectsV2 answer for `prefix`.
pub fn listed(xml: &str, prefix: &str) -> Vec<Entry> {
    let name = |key: &str| {
        key.strip_prefix(prefix)
            .map(|n| n.trim_end_matches('/').to_owned())
    };
    let files = values(xml, "Contents")
        .into_iter()
        .flat_map(|c| values(&c, "Key"))
        .filter_map(|key| name(&key))
        .filter(|n| !n.is_empty())
        .map(|name| Entry { name, dir: false });
    let dirs = values(xml, "CommonPrefixes")
        .into_iter()
        .flat_map(|c| values(&c, "Prefix"))
        .filter_map(|key| name(&key))
        .map(|name| Entry { name, dir: true });
    files.chain(dirs).collect()
}

pub fn next_token(xml: &str) -> Option<String> {
    let truncated = values(xml, "IsTruncated")
        .first()
        .is_some_and(|t| t == "true");
    truncated.then(|| values(xml, "NextContinuationToken").into_iter().next())?
}

/// The texts of all `<tag>` elements, entities decoded. Enough XML for
/// S3's answers, which do not nest an element in one of its own name.
pub(crate) fn values(xml: &str, tag: &str) -> Vec<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut found = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        let Some(end) = after.find(&close) else { break };
        found.push(unescape(&after[..end]));
        rest = &after[end + close.len()..];
    }
    found
}

/// `text` as XML element content.
pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult><Name>shared</Name><Prefix>noten/</Prefix><KeyCount>3</KeyCount>
<IsTruncated>true</IsTruncated><NextContinuationToken>abc</NextContinuationToken>
<Contents><Key>noten/ode,ly</Key><Size>12</Size></Contents>
<Contents><Key>noten/Tom &amp; Jerry.ly</Key><Size>3</Size></Contents>
<Contents><Key>noten/</Key><Size>0</Size></Contents>
<CommonPrefixes><Prefix>noten/alt/</Prefix></CommonPrefixes>
</ListBucketResult>"#;

    fn file(name: &str) -> Entry {
        Entry {
            name: name.into(),
            dir: false,
        }
    }

    #[test]
    fn listings_name_files_and_directories_in_the_prefix() {
        let dir = Entry {
            name: "alt".into(),
            dir: true,
        };
        assert_eq!(
            listed(LISTING, "noten/"),
            [file("ode,ly"), file("Tom & Jerry.ly"), dir]
        );
        assert_eq!(next_token(LISTING).as_deref(), Some("abc"));
        assert_eq!(next_token("<IsTruncated>false</IsTruncated>"), None);
    }

    #[test]
    fn errors_bring_their_message() {
        let cases = [
            (
                "<Error><Code>AccessDenied</Code><Message>Forbidden: no key</Message></Error>",
                Some("Forbidden: no key"),
            ),
            ("", None),
        ];
        for (xml, want) in cases {
            assert_eq!(message(xml).as_deref(), want, "{xml}");
        }
    }

    #[test]
    fn keys_go_below_the_prefix() {
        let cases = [
            ("", "", ""),
            ("", "a/b", "a/b"),
            ("projects", "", "projects/"),
            ("projects", "a/", "projects/a/"),
            ("projects", "a/b", "projects/a/b"),
        ];
        for (prefix, key, want) in cases {
            let space = Shared {
                bucket: "shared".into(),
                prefix: prefix.into(),
                ..Shared::default()
            };
            assert_eq!(space.in_bucket(key), want, "{prefix} {key}");
            let place = if prefix.is_empty() {
                "shared".to_owned()
            } else {
                format!("shared/{prefix}")
            };
            assert_eq!(space.place(), place, "{prefix}");
        }
    }

    #[test]
    fn settings_need_endpoint_bucket_and_key() {
        let complete = Shared {
            endpoint: "https://objs.m11s.de".into(),
            bucket: "shared".into(),
            prefix: "noten".into(),
            region: "garage".into(),
            access_key: "GK1".into(),
            secret_key: "s3cr3t".into(),
        };
        assert_eq!(Shared::parse(&complete.to_text()), Some(complete.clone()));
        let cases = [
            ("endpoint = https://x\nbucket = b\naccess_key = k\n", None),
            (
                "endpoint=https://x\nbucket=b\naccess_key=k\nsecret_key=s=1\n",
                Some(Shared {
                    endpoint: "https://x".into(),
                    bucket: "b".into(),
                    prefix: String::new(),
                    region: String::new(),
                    access_key: "k".into(),
                    secret_key: "s=1".into(),
                }),
            ),
        ];
        for (text, want) in cases {
            assert_eq!(Shared::parse(text), want, "{text}");
        }
    }
}
