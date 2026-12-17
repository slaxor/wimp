// SPDX-License-Identifier: GPL-3.0-only
//! The shared space: `/shared` as a bucket on an S3 server such as
//! Garage, so that several browsers see the same files. Its settings
//! are a local file, `CONFIG`; the page has a form for them. Requests
//! are synchronous, so the store stays synchronous and the page waits
//! while one runs. Whoever saves last wins.

use std::io;
use std::path::Path;

use web_sys::{Url, XmlHttpRequest};

use super::{js_error, local};
use crate::store::Entry;
use crate::store::s3::{self, Shared};
use crate::store::sigv4::{self, Request, Signer};

const CONFIG: &str = "/home/.config/wimp/shared";

/// The shared space and the object key for `path`, if `path` is in it.
pub fn at(path: &Path) -> Option<(Shared, String)> {
    let rest = path.strip_prefix(Shared::MOUNT).ok()?;
    let key = rest.to_string_lossy().into_owned();
    Some((Shared::load()?, key))
}

struct Response {
    status: u16,
    body: Vec<u8>,
}

impl Shared {
    /// Where the shared space appears in the store.
    pub const MOUNT: &'static str = "/shared";

    /// The shared space as last set up, if it is.
    pub fn load() -> Option<Shared> {
        local::read(Path::new(CONFIG))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| Shared::parse(&text))
    }

    /// Keeps these settings for the next requests and page loads.
    pub fn save(&self) -> io::Result<()> {
        local::write(Path::new(CONFIG), self.to_text().as_bytes())
    }

    /// Takes the shared space away; its files stay on the server.
    pub fn forget() -> io::Result<()> {
        local::remove_file(Path::new(CONFIG))
    }

    /// The object `key`.
    pub fn get(&self, key: &str) -> io::Result<Vec<u8>> {
        Ok(self.request("GET", key, &[], &[])?.body)
    }

    /// Gives up the multipart upload `upload_id` to `key`: the server
    /// drops its parts.
    pub fn abort_upload(&self, key: &str, upload_id: &str) -> io::Result<()> {
        match self.request("DELETE", key, &[("uploadId", upload_id)], &[]) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done.map(drop),
        }
    }

    /// Writes `bytes` to the object `key`.
    pub fn put(&self, key: &str, bytes: &[u8]) -> io::Result<()> {
        self.request("PUT", key, &[], bytes).map(drop)
    }

    /// Deletes the object `key`.
    pub fn delete(&self, key: &str) -> io::Result<()> {
        self.request("DELETE", key, &[], &[]).map(drop)
    }

    /// Makes the directory `key`: an empty object `key/`, so that it is
    /// there while nothing is in it. Directories above it need none.
    pub fn create_dir(&self, key: &str) -> io::Result<()> {
        if key.is_empty() {
            return Ok(());
        }
        self.put(&format!("{key}/"), &[])
    }

    /// Removes the empty directory `key`: its object, if it has one.
    pub fn remove_dir(&self, key: &str) -> io::Result<()> {
        if key.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the shared space stays",
            ));
        }
        if !self.list(key)?.is_empty() {
            return Err(io::ErrorKind::DirectoryNotEmpty.into());
        }
        match self.delete(&format!("{key}/")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done,
        }
    }

    /// Whether the object `key` exists.
    pub fn is_file(&self, key: &str) -> bool {
        !key.is_empty() && self.request("HEAD", key, &[], &[]).is_ok()
    }

    /// Whether `key` is a directory: the root, one made empty (see
    /// [`Shared::create_dir`]), or a prefix with objects below.
    pub fn is_dir(&self, key: &str) -> bool {
        key.is_empty()
            || self.is_file(&format!("{key}/"))
            || self
                .page(&format!("{key}/"), None, None)
                .is_ok_and(|(entries, _)| !entries.is_empty())
    }

    /// The files and directories directly in the directory `key`.
    pub fn list(&self, key: &str) -> io::Result<Vec<Entry>> {
        let prefix = if key.is_empty() {
            String::new()
        } else {
            format!("{key}/")
        };
        let mut entries = Vec::new();
        let mut token = None;
        loop {
            let (page, next) = self.page(&prefix, Some("/"), token.as_deref())?;
            entries.extend(page);
            match next {
                Some(next) => token = Some(next),
                None => return Ok(entries),
            }
        }
    }

    /// One page of ListObjectsV2 under `prefix`, and the token for the
    /// next if there is one.
    fn page(
        &self,
        prefix: &str,
        delimiter: Option<&str>,
        token: Option<&str>,
    ) -> io::Result<(Vec<Entry>, Option<String>)> {
        let mut query = vec![("list-type", "2"), ("prefix", prefix)];
        query.extend(delimiter.map(|d| ("delimiter", d)));
        query.extend(token.map(|t| ("continuation-token", t)));
        let body = self.request("GET", "", &query, &[])?.body;
        let xml = String::from_utf8_lossy(&body);
        Ok((s3::listed(&xml, prefix), s3::next_token(&xml)))
    }

    /// Sends a signed request for the object `key` (the bucket for an
    /// empty key) and waits for the answer.
    fn request(
        &self,
        method: &str,
        key: &str,
        query: &[(&str, &str)],
        body: &[u8],
    ) -> io::Result<Response> {
        let (url, headers) = self.signed(method, key, query, Some(body))?;
        let response = send(&url, method, body, &headers)?;
        match response.status {
            200..=299 => Ok(response),
            404 => Err(io::ErrorKind::NotFound.into()),
            403 => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                failure(&response),
            )),
            _ => Err(io::Error::other(failure(&response))),
        }
    }

    /// The URL and signed headers of a request for the object `key`:
    /// `body` hashed into the signature, or, `None`, sent unsigned.
    pub(super) fn signed(
        &self,
        method: &str,
        key: &str,
        query: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> io::Result<(String, Vec<(&'static str, String)>)> {
        let host = Url::new(&self.endpoint).map_err(js_error)?.host();
        let path = if key.is_empty() {
            format!("/{}", self.bucket)
        } else {
            format!("/{}/{key}", self.bucket)
        };
        let time = now();
        let request = Request {
            method,
            host: &host,
            path: &path,
            query,
            body: body.unwrap_or_default(),
            time: &time,
        };
        let signer = Signer {
            access_key: &self.access_key,
            secret_key: &self.secret_key,
            region: if self.region.is_empty() {
                "garage"
            } else {
                &self.region
            },
        };
        let headers = match body {
            Some(_) => signer.headers(&request),
            None => signer.headers_unsigned(&request),
        };
        Ok((self.url(&path, query), headers.into()))
    }

    fn url(&self, path: &str, query: &[(&str, &str)]) -> String {
        let base = format!(
            "{}{}",
            self.endpoint.trim_end_matches('/'),
            sigv4::encoded_path(path)
        );
        match sigv4::encoded_query(query) {
            q if q.is_empty() => base,
            q => format!("{base}?{q}"),
        }
    }
}

/// Sends `request` to `url` with `headers` and waits. The answer comes as
/// "x-user-defined" text, whose characters carry one byte each.
fn send(url: &str, method: &str, body: &[u8], headers: &[(&str, String)]) -> io::Result<Response> {
    let xhr = XmlHttpRequest::new().map_err(js_error)?;
    xhr.open_with_async(method, url, false).map_err(js_error)?;
    xhr.override_mime_type("text/plain; charset=x-user-defined")
        .map_err(js_error)?;
    for (name, value) in headers {
        xhr.set_request_header(name, value).map_err(js_error)?;
    }
    let sent = if body.is_empty() {
        xhr.send()
    } else {
        xhr.send_with_opt_u8_array(Some(body))
    };
    sent.map_err(|_| {
        io::Error::other("no answer from the shared space: unreachable, or it refused the key")
    })?;
    let text = xhr.response_text().map_err(js_error)?.unwrap_or_default();
    Ok(Response {
        status: xhr.status().map_err(js_error)?,
        body: text.chars().map(|c| (u32::from(c) & 0xff) as u8).collect(),
    })
}

/// The time as SigV4 wants it: `YYYYMMDDTHHMMSSZ`.
fn now() -> String {
    let iso = String::from(js_sys::Date::new_0().to_iso_string());
    let seconds: String = iso
        .chars()
        .take(19)
        .filter(|c| *c != '-' && *c != ':')
        .collect();
    format!("{seconds}Z")
}

fn failure(response: &Response) -> String {
    s3::message(&String::from_utf8_lossy(&response.body))
        .unwrap_or_else(|| format!("shared space answered {}", response.status))
}
