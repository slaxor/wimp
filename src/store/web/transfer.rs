// SPDX-License-Identifier: GPL-3.0-only
//! Large files to the shared space in parts, from the file the user
//! chose: the browser reads each part from disk and sends it, so the
//! bytes never pass through wasm. A part that fails is sent again after
//! a pause growing to a minute, for as long as the page is open. The
//! parts that arrived are noted in local storage: choosing the same file
//! again continues the upload, also after the page was closed or the
//! computer restarted. While parts are on their way, closing the page
//! asks first.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use js_sys::Promise;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, Event, ProgressEvent, XmlHttpRequest};

use super::local;
use super::shared;
use crate::store::multipart::{self, Unfinished};
use crate::store::s3::{self, Shared};

/// Notes of unfinished uploads are named this and the space and key.
const NOTE: &str = "upload:";
/// The longest pause before a part is sent again, in milliseconds.
const LONGEST_PAUSE: i32 = 60_000;

thread_local! {
    /// How many uploads run: while any does, leaving the page asks.
    static RUNNING: Cell<u32> = const { Cell::new(0) };
}

/// Sends `file` to `path` in the shared space, continuing an upload of
/// the same file begun before. `progress` hears the bytes there so far
/// and the size; `done` the outcome, for the user.
pub fn send(
    file: Blob,
    modified: u64,
    path: &Path,
    progress: impl Fn(u64, u64) + 'static,
    done: impl FnOnce(Result<String, String>) + 'static,
) {
    let path = path.to_owned();
    spawn_local(async move {
        running(1);
        let outcome = upload(&file, modified, &path, Rc::new(progress)).await;
        running(-1);
        done(outcome.map(|()| format!("Stored {}", path.display())));
    });
}

/// The uploads to the directory `dir` in the shared space that were
/// begun and not finished.
pub fn unfinished(dir: &Path) -> Vec<Unfinished> {
    let Some((space, key)) = shared::at(dir) else {
        return Vec::new();
    };
    let prefix = if key.is_empty() {
        String::new()
    } else {
        format!("{key}/")
    };
    local::notes(&note_prefix(&space))
        .iter()
        .filter_map(|text| Unfinished::parse(text))
        .filter(|u| {
            u.key
                .strip_prefix(&prefix)
                .is_some_and(|name| !name.contains('/'))
        })
        .collect()
}

/// Gives up the unfinished upload to `path`: the server drops its parts.
pub fn abandon(path: &Path) -> std::io::Result<()> {
    let Some((space, key)) = shared::at(path) else {
        return Err(std::io::ErrorKind::NotFound.into());
    };
    let name = note_name(&space, &key);
    let Some(unfinished) = local::note(&name).and_then(|t| Unfinished::parse(&t)) else {
        return Err(std::io::ErrorKind::NotFound.into());
    };
    let aborted = space.abort_upload(&key, &unfinished.upload_id);
    local::drop_note(&name);
    aborted
}

/// Why a request did not get through.
enum Stop {
    /// No connection, or the server's passing trouble: worth another go.
    Again(String),
    /// The server no longer knows the upload: start over.
    Gone,
    /// Refused for good, said for the user.
    Failed(String),
}

impl Stop {
    fn why(self) -> String {
        match self {
            Stop::Again(why) | Stop::Failed(why) => why,
            Stop::Gone => "the server forgot the upload".into(),
        }
    }
}

async fn upload(
    file: &Blob,
    modified: u64,
    path: &Path,
    progress: Rc<dyn Fn(u64, u64)>,
) -> Result<(), String> {
    let (space, key) = shared::at(path).ok_or("not in a mount")?;
    let name = note_name(&space, &key);
    let size = file.size() as u64;
    let mut unfinished = match local::note(&name).and_then(|t| Unfinished::parse(&t)) {
        Some(u) if u.same_file(size, modified) => u,
        Some(stale) => {
            let _ = space.abort_upload(&key, &stale.upload_id);
            begin(&space, &key, size, modified).await?
        }
        None => begin(&space, &key, size, modified).await?,
    };
    keep(&name, &unfinished)?;
    match send_parts(&space, file, &name, &mut unfinished, &progress).await {
        Ok(()) => {}
        Err(Stop::Gone) => {
            local::drop_note(&name);
            return Err(format!(
                "{}: the server forgot the upload; choose the file again to start over",
                path.display()
            ));
        }
        Err(stop) => return Err(format!("{}: {}", path.display(), stop.why())),
    }
    let xml = unfinished.complete_xml().ok_or("parts missing")?;
    let query = [("uploadId", unfinished.upload_id.as_str())];
    let answer = request(&space, "POST", &key, &query, Body::Text(&xml), None)
        .await
        .map_err(Stop::why)?;
    if answer.text.contains("<Error>") {
        return Err(s3::message(&answer.text).unwrap_or(answer.text));
    }
    local::drop_note(&name);
    Ok(())
}

/// Opens an upload on the server and notes it.
async fn begin(space: &Shared, key: &str, size: u64, modified: u64) -> Result<Unfinished, String> {
    let answer = request(space, "POST", key, &[("uploads", "")], Body::Text(""), None)
        .await
        .map_err(Stop::why)?;
    let id = multipart::upload_id(&answer.text).ok_or("the server gave no upload id")?;
    Ok(Unfinished::new(key, &id, size, modified))
}

/// Sends the parts still missing, each until it arrives, noting each.
async fn send_parts(
    space: &Shared,
    file: &Blob,
    name: &str,
    unfinished: &mut Unfinished,
    progress: &Rc<dyn Fn(u64, u64)>,
) -> Result<(), Stop> {
    let total = unfinished.size;
    for part in unfinished.missing() {
        let slice = file
            .slice_with_f64_and_f64(part.start as f64, part.end as f64)
            .map_err(|e| Stop::Failed(format!("{e:?}")))?;
        let number = part.number.to_string();
        let query = [
            ("partNumber", number.as_str()),
            ("uploadId", unfinished.upload_id.as_str()),
        ];
        let before = unfinished.uploaded();
        let report = Rc::clone(progress);
        let sending: Rc<dyn Fn(u64)> = Rc::new(move |sent| report(before + sent, total));
        let mut pause = 1000;
        let answer = loop {
            match request(
                space,
                "PUT",
                &unfinished.key,
                &query,
                Body::Blob(&slice),
                Some(&sending),
            )
            .await
            {
                Err(Stop::Again(_)) => {
                    sleep(pause).await;
                    pause = (pause * 2).min(LONGEST_PAUSE);
                }
                done => break done?,
            }
        };
        let etag = answer
            .etag
            .ok_or_else(|| Stop::Failed("no ETag: the bucket's CORS must expose it".into()))?;
        unfinished.sent(part.number, &etag);
        keep(name, unfinished).map_err(Stop::Failed)?;
        progress(unfinished.uploaded(), total);
    }
    Ok(())
}

fn keep(name: &str, unfinished: &Unfinished) -> Result<(), String> {
    local::keep_note(name, &unfinished.to_text()).map_err(|e| e.to_string())
}

fn note_prefix(space: &Shared) -> String {
    format!(
        "{NOTE}{}/{}/{}",
        space.endpoint.trim_end_matches('/'),
        space.bucket,
        space.in_bucket("")
    )
}

fn note_name(space: &Shared, key: &str) -> String {
    format!("{}{key}", note_prefix(space))
}

/// What a request sends.
enum Body<'a> {
    Text(&'a str),
    /// Sent as it is, unsigned.
    Blob(&'a Blob),
}

/// What came back: status, text and the ETag header.
struct Answer {
    text: String,
    etag: Option<String>,
}

/// Sends a signed request and waits without blocking the page; `sent`
/// hears how much of the body went out. Network failures and the
/// server's passing troubles (5xx, 408, 429) can be tried again.
async fn request(
    space: &Shared,
    method: &str,
    key: &str,
    query: &[(&str, &str)],
    body: Body<'_>,
    sent: Option<&Rc<dyn Fn(u64)>>,
) -> Result<Answer, Stop> {
    let failed = |e: JsValue| Stop::Failed(format!("{e:?}"));
    let signed_body = match body {
        Body::Text(text) => Some(text.as_bytes()),
        Body::Blob(_) => None,
    };
    let (url, headers) = space
        .signed(method, key, query, signed_body)
        .map_err(|e| Stop::Failed(e.to_string()))?;
    let xhr = XmlHttpRequest::new().map_err(failed)?;
    xhr.open_with_async(method, &url, true).map_err(failed)?;
    for (name, value) in &headers {
        xhr.set_request_header(name, value).map_err(failed)?;
    }
    let on_progress = sent.map(|sent| {
        let sent = Rc::clone(sent);
        Closure::<dyn Fn(ProgressEvent)>::new(move |e: ProgressEvent| sent(e.loaded() as u64))
    });
    if let Some(on_progress) = &on_progress {
        xhr.upload()
            .map_err(failed)?
            .set_onprogress(Some(on_progress.as_ref().unchecked_ref()));
    }
    let finished = Promise::new(&mut |resolve, reject| {
        xhr.set_onload(Some(&resolve));
        xhr.set_onerror(Some(&reject));
        xhr.set_onabort(Some(&reject));
        xhr.set_ontimeout(Some(&reject));
    });
    match body {
        Body::Text(text) => xhr.send_with_opt_str(Some(text)),
        Body::Blob(blob) => xhr.send_with_opt_blob(Some(blob)),
    }
    .map_err(failed)?;
    JsFuture::from(finished)
        .await
        .map_err(|_| Stop::Again("no connection".into()))?;
    drop(on_progress);
    let status = xhr.status().map_err(failed)?;
    let text = xhr.response_text().ok().flatten().unwrap_or_default();
    match status {
        200..=299 => Ok(Answer {
            etag: xhr.get_response_header("etag").ok().flatten(),
            text,
        }),
        404 if text.contains("NoSuchUpload") => Err(Stop::Gone),
        408 | 429 | 500..=599 => Err(Stop::Again(format!("the server answered {status}"))),
        _ => Err(Stop::Failed(
            s3::message(&text).unwrap_or_else(|| format!("the server answered {status}")),
        )),
    }
}

/// Waits `ms` milliseconds without blocking the page.
async fn sleep(ms: i32) {
    let wait = Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = JsFuture::from(wait).await;
}

/// Counts running uploads; leaving the page asks while any runs.
fn running(change: i32) {
    let count = RUNNING.with(|r| {
        let count = r.get().saturating_add_signed(change);
        r.set(count);
        count
    });
    let Some(window) = web_sys::window() else {
        return;
    };
    match count {
        0 => window.set_onbeforeunload(None),
        1 if change > 0 => {
            let ask = Closure::<dyn Fn(Event)>::new(|e: Event| e.prevent_default());
            window.set_onbeforeunload(Some(ask.as_ref().unchecked_ref()));
            ask.forget();
        }
        _ => {}
    }
}
