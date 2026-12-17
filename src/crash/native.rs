// SPDX-License-Identifier: GPL-3.0-only
//! Crash reports natively: the reports are shown by the program started
//! again with `WIMP_CRASH_REPORTS` set, and sent over HTTPS.

use std::io;
use std::process::{Command, Stdio};
use std::sync::Arc;

use ureq::Agent;
use ureq::tls::{TlsConfig, TlsProvider};

use super::view::CrashView;
use super::{Destination, Setup, pending, report::Utc};
use crate::frontend;
use crate::store::sigv4::{self, Request, Signer};
use crate::time::SystemTime;

/// Set in the environment of the process that shows the reports.
const SHOWING: &str = "WIMP_CRASH_REPORTS";
const WINDOW_SIZE: (u32, u32) = (640, 480);

/// In the process started to show reports: shows them and ends the
/// process. Otherwise offers the reports left from earlier runs.
pub(super) fn init(setup: &Setup) {
    if std::env::var_os(SHOWING).is_some() {
        std::process::exit(show(setup));
    }
    if !pending().is_empty() {
        crashed();
    }
}

/// Starts the program again to show the reports.
pub(super) fn crashed() {
    let started = std::env::current_exe().and_then(|exe| {
        Command::new(exe)
            .env(SHOWING, "1")
            .stdin(Stdio::null())
            .spawn()
    });
    if let Err(e) = started {
        frontend::report(&format!("crash report window: {e}"));
    }
}

/// A window for each report until all are closed; the exit status.
fn show(setup: &Setup) -> i32 {
    let views: Vec<CrashView> = pending().into_iter().map(CrashView::new).collect();
    if views.is_empty() {
        return 0;
    }
    let app = format!("{}-crash", setup.app);
    match frontend::run(&app, WINDOW_SIZE, views) {
        Ok(()) => 0,
        Err(e) => {
            frontend::report(&format!("{app}: {e}"));
            1
        }
    }
}

/// The operating system's name and version, where it tells.
pub(super) fn system() -> String {
    match std::env::consts::OS {
        "linux" => std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|text| os_release_name(&text)),
        "macos" => std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist")
            .ok()
            .and_then(|text| plist_version(&text))
            .map(|v| format!("macOS {v}")),
        _ => None,
    }
    .unwrap_or_else(|| "(version unknown)".into())
}

/// `PRETTY_NAME` of an os-release file.
fn os_release_name(text: &str) -> Option<String> {
    let value = text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))?;
    Some(value.trim_matches('"').to_owned())
}

/// `ProductVersion` of macOS's SystemVersion.plist.
fn plist_version(text: &str) -> Option<String> {
    let after = &text[text.find("<key>ProductVersion</key>")?..];
    let start = after.find("<string>")? + "<string>".len();
    let end = after[start..].find("</string>")? + start;
    Some(after[start..end].to_owned())
}

/// Stores `body` as `key` in the bucket of `to`.
pub(super) fn upload(to: &Destination, key: &str, body: &[u8]) -> io::Result<()> {
    let host = host(to.endpoint);
    let path = format!("/{}/{key}", to.bucket);
    let time = Utc::at(SystemTime::now()).compact();
    let request = Request {
        method: "PUT",
        host,
        path: &path,
        query: &[],
        body,
        time: &time,
    };
    let signer = Signer {
        access_key: to.access_key,
        secret_key: to.secret_key,
        region: to.region,
    };
    let url = format!(
        "{}{}",
        to.endpoint.trim_end_matches('/'),
        sigv4::encoded_path(&path)
    );
    let mut put = agent()
        .put(&url)
        .header("content-type", "text/plain; charset=utf-8");
    for (name, value) in signer.headers(&request) {
        put = put.header(name, value);
    }
    let mut response = put.send(body).map_err(io::Error::other)?;
    match response.status().as_u16() {
        200..=299 => Ok(()),
        status => {
            let answer = response.body_mut().read_to_string().unwrap_or_default();
            Err(io::Error::other(format!("{status} {}", answer.trim())))
        }
    }
}

/// An HTTP client with rustls on ring, that reads error answers too.
#[expect(
    deprecated,
    reason = "ring lacks post-quantum key exchange, which crash reports do without; aws-lc would add a large C build"
)]
fn agent() -> Agent {
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(crypto)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .build()
        .new_agent()
}

/// The host (and port) of `endpoint`, a URL.
fn host(endpoint: &str) -> &str {
    let rest = endpoint.split_once("://").map_or(endpoint, |(_, r)| r);
    rest.split('/').next().unwrap_or(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_name_themselves() {
        let os_release = "NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nID=ubuntu\n";
        let plist = "<dict>\n\t<key>ProductName</key>\n\t<string>macOS</string>\n\
                     \t<key>ProductVersion</key>\n\t<string>15.2</string>\n</dict>";
        assert_eq!(
            os_release_name(os_release).as_deref(),
            Some("Ubuntu 24.04.1 LTS")
        );
        assert_eq!(plist_version(plist).as_deref(), Some("15.2"));
        assert_eq!(os_release_name("ID=nixos\n"), None);
    }

    #[test]
    fn hosts_come_from_endpoints() {
        let cases = [
            ("https://objs.example.org", "objs.example.org"),
            ("https://objs.example.org/", "objs.example.org"),
            ("http://localhost:3900", "localhost:3900"),
        ];
        for (endpoint, want) in cases {
            assert_eq!(host(endpoint), want);
        }
    }
}
