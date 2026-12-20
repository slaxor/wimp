// SPDX-License-Identifier: GPL-3.0-only
//! A guest's view of the mounts the host of its shared session lends
//! (see [`crate::share::Grant`]): their names cover the guest's own
//! mounts while the session lasts. What is in a directory comes from the
//! host and is kept a while; until it has come, the store answers that
//! it is asking ([`io::ErrorKind::WouldBlock`]) and the question waits
//! in [`take_asks`]. The answer refreshes the windows on that directory.
//! Contents go between the guest and the bucket, by the URLs the host
//! signed; nothing here holds a key.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::{Component, Path, PathBuf};

use js_sys::{Array, Uint8Array};
use web_sys::{Blob, FormData, XmlHttpRequest};

use super::js_error;
use super::shared::{Response, send};
use crate::share::{Grant, Granted, Mode, Upload};
use crate::store::Entry;

/// How long a grant is used, in ms: less than its URLs work (see
/// [`crate::store::lending::LIFETIME`]), so none runs out on the way.
const FRESH: f64 = 240_000.0;

#[derive(Default)]
struct Lent {
    mounts: Vec<(String, Mode)>,
    /// Directory, its grant and when it came.
    grants: HashMap<PathBuf, (Grant, f64)>,
    /// Asked and not answered yet.
    asking: BTreeSet<PathBuf>,
    /// To ask.
    asks: Vec<PathBuf>,
}

thread_local! {
    static LENT: RefCell<Lent> = RefCell::default();
}

/// The host lends `mounts` now: none ends what was lent.
/// Grants of mounts no longer lent, or lent otherwise, are dropped.
pub fn offered(mounts: Vec<(String, Mode)>) {
    LENT.with_borrow_mut(|lent| {
        if mounts.is_empty() {
            *lent = Lent::default();
            return;
        }
        let unchanged: Vec<String> = mounts
            .iter()
            .filter(|m| lent.mounts.contains(m))
            .map(|(name, _)| name.clone())
            .collect();
        lent.grants
            .retain(|dir, _| unchanged.iter().any(|n| mount_of(dir) == Some(n)));
        lent.mounts = mounts;
    });
}

/// The mounts lent now.
pub fn mounts() -> Vec<(String, Mode)> {
    LENT.with_borrow(|lent| lent.mounts.clone())
}

/// The host's answer came; the directory it is for.
pub fn granted(grant: Grant) -> PathBuf {
    let dir = PathBuf::from(&grant.dir);
    LENT.with_borrow_mut(|lent| {
        lent.asking.remove(&dir);
        lent.grants.insert(dir.clone(), (grant, now()));
    });
    dir
}

/// The directories to ask the host for, once each.
pub fn take_asks() -> Vec<String> {
    LENT.with_borrow_mut(|lent| {
        std::mem::take(&mut lent.asks)
            .into_iter()
            .map(|dir| dir.to_string_lossy().into_owned())
            .collect()
    })
}

/// Whether `path` is in a lent mount.
pub fn covers(path: &Path) -> bool {
    lent_mode(path).is_some()
}

pub fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    let (grant, fresh) = grant(dir)?;
    if !fresh {
        ask(dir);
    }
    let entries = grant
        .entries
        .iter()
        .map(|e| Entry {
            name: e.name.clone(),
            dir: e.dir,
        })
        .collect();
    Ok(entries)
}

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let entry = entry(path)?;
    if entry.get.is_empty() {
        return Err(denied(path, "may not be read"));
    }
    let response = send(&entry.get, "GET", &[], &[])?;
    ok(path, &response)?;
    Ok(response.body)
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    put(path, "", bytes)
}

pub fn create_dir_all(path: &Path) -> io::Result<()> {
    if is_dir(path) {
        return Ok(());
    }
    put(path, "/", b"")
}

pub fn remove_file(path: &Path) -> io::Result<()> {
    remove(path)
}

pub fn remove_dir(path: &Path) -> io::Result<()> {
    if lent_root(path) {
        return Err(denied(path, "is the host's, it stays"));
    }
    if let Ok((grant, true)) = grant(path)
        && !grant.entries.is_empty()
    {
        return Err(io::ErrorKind::DirectoryNotEmpty.into());
    }
    remove(path)
}

pub fn is_dir(path: &Path) -> bool {
    lent_root(path) || entry(path).is_ok_and(|e| e.dir)
}

pub fn is_file(path: &Path) -> bool {
    entry(path).is_ok_and(|e| !e.dir)
}

/// The largest file that goes in at once: it passes through memory.
pub const LARGEST: u64 = 256 * 1024 * 1024;

/// Puts `bytes` at `path`, with the form of the nearest directory above
/// it that has one: its policy takes every key below it.
fn put(path: &Path, suffix: &str, bytes: &[u8]) -> io::Result<()> {
    let (dir, _) = parent_and_name(path)?;
    let (upload, below) = upload_above(path)?;
    let form = FormData::new().map_err(js_error)?;
    form.append_with_str("key", &format!("{}{below}{suffix}", upload.key))
        .map_err(js_error)?;
    for (field, value) in &upload.fields {
        form.append_with_str(field, value).map_err(js_error)?;
    }
    let parts = Array::of1(&Uint8Array::from(bytes));
    let blob = Blob::new_with_u8_array_sequence(&parts).map_err(js_error)?;
    form.append_with_blob("file", &blob).map_err(js_error)?;
    let xhr = XmlHttpRequest::new().map_err(js_error)?;
    xhr.open_with_async("POST", &upload.url, false)
        .map_err(js_error)?;
    xhr.send_with_opt_form_data(Some(&form)).map_err(|_| {
        io::Error::other(
            "no answer from the bucket's server: unreachable, or its CORS rules leave out POST",
        )
    })?;
    let status = xhr.status().map_err(js_error)?;
    forget(dir);
    match status {
        200..=299 => Ok(()),
        status => Err(io::Error::other(format!(
            "{}: the bucket's server answered {status}",
            path.display()
        ))),
    }
}

fn remove(path: &Path) -> io::Result<()> {
    let entry = entry(path)?;
    if entry.delete.is_empty() {
        return Err(denied(path, "may not be deleted"));
    }
    let response = send(&entry.delete, "DELETE", &[], &[])?;
    if let Some(dir) = path.parent() {
        forget(dir);
    }
    ok(path, &response)
}

/// `path`'s entry in its directory's fresh grant.
fn entry(path: &Path) -> io::Result<Granted> {
    let (dir, name) = parent_and_name(path)?;
    let (grant, fresh) = grant(dir)?;
    if !fresh {
        return Err(asking(dir));
    }
    grant
        .entries
        .into_iter()
        .find(|e| e.name == name)
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// `dir`'s grant and whether it is fresh; asked for if there is none.
fn grant(dir: &Path) -> io::Result<(Grant, bool)> {
    let Some((grant, fresh)) = kept(dir) else {
        return Err(asking(dir));
    };
    if grant.problem.is_empty() {
        return Ok((grant, fresh));
    }
    if !fresh {
        ask(dir);
    }
    Err(io::Error::other(format!(
        "{}: {}",
        dir.display(),
        grant.problem
    )))
}

/// The upload form of the nearest directory above `path` with a fresh
/// grant, and `path` below it; asks for the directory `path` is in if
/// none has one.
fn upload_above(path: &Path) -> io::Result<(Upload, String)> {
    for dir in path.ancestors().skip(1).take_while(|dir| covers(dir)) {
        let Some((grant, true)) = kept(dir).filter(|(g, _)| g.problem.is_empty()) else {
            continue;
        };
        let Some(upload) = grant.upload else {
            return Err(denied(path, "may not be written"));
        };
        let below = path
            .strip_prefix(dir)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        return Ok((upload, below.to_string_lossy().into_owned()));
    }
    let (dir, _) = parent_and_name(path)?;
    Err(asking(dir))
}

/// `dir`'s grant, if one came, and whether it is fresh.
fn kept(dir: &Path) -> Option<(Grant, bool)> {
    let (grant, at) = LENT.with_borrow(|lent| lent.grants.get(dir).cloned())?;
    Some((grant, now() - at < FRESH))
}

/// Asks for `dir`, unless that is under way; the error that says so.
fn asking(dir: &Path) -> io::Error {
    ask(dir);
    io::Error::new(io::ErrorKind::WouldBlock, "asking the host")
}

fn ask(dir: &Path) {
    LENT.with_borrow_mut(|lent| {
        if lent.asking.insert(dir.to_owned()) {
            lent.asks.push(dir.to_owned());
        }
    });
}

/// `dir` changed here: asked for again.
fn forget(dir: &Path) {
    LENT.with_borrow_mut(|lent| {
        lent.grants.remove(dir);
    });
    ask(dir);
}

fn lent_mode(path: &Path) -> Option<Mode> {
    let name = mount_of(path)?;
    LENT.with_borrow(|lent| {
        lent.mounts
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, mode)| *mode)
    })
}

/// Whether `path` is a lent mount itself.
fn lent_root(path: &Path) -> bool {
    covers(path) && path.components().count() == 2
}

/// The name of the top-level directory `path` is in.
fn mount_of(path: &Path) -> Option<&str> {
    let mut parts = path.components();
    match (parts.next(), parts.next()) {
        (Some(Component::RootDir), Some(Component::Normal(name))) => name.to_str(),
        _ => None,
    }
}

fn parent_and_name(path: &Path) -> io::Result<(&Path, String)> {
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => Ok((dir, name.to_string_lossy().into_owned())),
        _ => Err(io::ErrorKind::InvalidInput.into()),
    }
}

fn ok(path: &Path, response: &Response) -> io::Result<()> {
    match response.status {
        200..=299 => Ok(()),
        403 => Err(denied(path, "refused: the host's grant ran out or changed")),
        404 => Err(io::ErrorKind::NotFound.into()),
        status => Err(io::Error::other(format!(
            "{}: the bucket's server answered {status}",
            path.display()
        ))),
    }
}

fn denied(path: &Path, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{}: {why}", path.display()),
    )
}

fn now() -> f64 {
    js_sys::Date::now()
}
