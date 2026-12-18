// SPDX-License-Identifier: GPL-3.0-only
//! The store in the browser: local storage, except for the top-level
//! directories the mount table makes buckets on S3 servers, and those
//! the host of a shared session lends, which cover them meanwhile.

pub(crate) mod lent;
mod local;
pub(crate) mod shared;
pub(crate) mod transfer;

use std::io;
use std::path::{Component, Path, PathBuf};

use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, Url};

use super::{Entry, lending};
use crate::share::{Grant, Mode};

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    if lent::covers(path) {
        return lent::read(path);
    }
    match shared::at(path) {
        Some((space, key)) => space.get(&key),
        None => local::read(path),
    }
}

/// Local storage holds about 5 MB for the whole page, at a character a
/// byte; larger files never fit.
const LOCAL_LARGEST: u64 = 5 * 1024 * 1024;
/// Files to a mount go in parts (see [`transfer`]): S3 takes up
/// to 5 TiB.
const SHARED_LARGEST: u64 = 5 * 1024 * 1024 * 1024 * 1024;

/// The largest file that can be stored in `dir`, in bytes.
pub fn largest_file(dir: &Path) -> u64 {
    if lent::covers(dir) {
        return lent::LARGEST;
    }
    match shared::at(dir) {
        Some(_) => SHARED_LARGEST,
        None => LOCAL_LARGEST,
    }
}

/// Whether `path` is in a mount of this browser's.
pub fn is_shared(path: &Path) -> bool {
    !lent::covers(path) && shared::at(path).is_some()
}

pub fn unfinished_uploads(dir: &Path) -> Vec<super::Unfinished> {
    transfer::unfinished(dir)
        .into_iter()
        .filter_map(|u| {
            Some(super::Unfinished {
                name: Path::new(&u.key)
                    .file_name()?
                    .to_string_lossy()
                    .into_owned(),
                uploaded: u.uploaded(),
                size: u.size,
            })
        })
        .collect()
}

pub fn abandon_upload(path: &Path) -> io::Result<()> {
    transfer::abandon(path)
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if lent::covers(path) {
        return lent::write(path, bytes);
    }
    match shared::at(path) {
        Some((space, key)) => space.put(&key, bytes),
        None => local::write(path, bytes),
    }
}

pub fn create_dir_all(path: &Path) -> io::Result<()> {
    if lent::covers(path) {
        return lent::create_dir_all(path);
    }
    match shared::at(path) {
        Some((space, key)) => space.create_dir(&key),
        None => local::create_dir_all(path),
    }
}

pub fn remove_dir(path: &Path) -> io::Result<()> {
    if lent::covers(path) {
        return lent::remove_dir(path);
    }
    match shared::at(path) {
        Some((space, key)) => space.remove_dir(&key),
        None => local::remove_dir(path),
    }
}

/// Neither local storage nor a mount renames: the store copies
/// and removes instead.
pub fn rename(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn remove_file(path: &Path) -> io::Result<()> {
    if lent::covers(path) {
        return lent::remove_file(path);
    }
    match shared::at(path) {
        Some((space, key)) => space.delete(&key),
        None => local::remove_file(path),
    }
}

pub fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    if lent::covers(dir) {
        return lent::list(dir);
    }
    if let Some((space, key)) = shared::at(dir) {
        return space.list(&key);
    }
    let mut entries = local::list(dir)?;
    if dir.parent().is_none() {
        let mounts = shared::mounts().unwrap_or_default();
        let lent: Vec<String> = lent::mounts().into_iter().map(|(name, _)| name).collect();
        let tops = mounts.names().map(str::to_owned).chain(lent);
        let mut tops: Vec<String> = tops.collect();
        tops.sort();
        tops.dedup();
        entries.retain(|e| !tops.contains(&e.name));
        entries.extend(tops.into_iter().map(|name| Entry { name, dir: true }));
    }
    Ok(entries)
}

pub fn is_dir(path: &Path) -> bool {
    if lent::covers(path) {
        return lent::is_dir(path);
    }
    match shared::at(path) {
        Some((space, key)) => space.is_dir(&key),
        None => local::is_dir(path),
    }
}

pub fn is_file(path: &Path) -> bool {
    if lent::covers(path) {
        return lent::is_file(path);
    }
    match shared::at(path) {
        Some((space, key)) => space.is_file(&key),
        None => local::is_file(path),
    }
}

/// The host's mounts that guests may use, and how.
pub fn lent_mounts() -> Vec<(String, Mode)> {
    shared::mounts()
        .unwrap_or_default()
        .0
        .into_iter()
        .filter(|m| m.share != Mode::None)
        .map(|m| (m.name, m.share))
        .collect()
}

/// What a guest may have of `dir`, as the host's mount table says.
pub fn lend(dir: &str) -> Grant {
    let path = Path::new(dir);
    let plain = path.is_absolute()
        && path
            .components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
    if !plain {
        return lending::refused(dir, "not a directory of a lent mount");
    }
    let Ok(mounts) = shared::mounts() else {
        return lending::refused(dir, "the host's mount table does not read");
    };
    let Some((mount, key)) = mounts.at(path).filter(|(m, _)| m.share != Mode::None) else {
        return lending::refused(dir, "not lent");
    };
    let entries = if mount.share.reads() {
        match mount.space.list(&key) {
            Ok(entries) => entries,
            Err(e) => return lending::refused(dir, e.to_string()),
        }
    } else {
        Vec::new()
    };
    let now = (js_sys::Date::now() / 1000.0) as u64;
    lending::grant(&mount.space, mount.share, dir, &key, &entries, now)
}

pub fn home() -> Option<PathBuf> {
    Some(PathBuf::from(local::HOME))
}

pub fn current_dir() -> Option<PathBuf> {
    home()
}

/// A file in a mount is already kept off the page, like a native one:
/// only local storage's files are downloaded.
pub fn download(path: &Path) -> io::Result<()> {
    if is_shared(path) || lent::covers(path) {
        return Ok(());
    }
    let url = blob_url(path, "application/octet-stream")?;
    let link: HtmlAnchorElement = document()?
        .create_element("a")
        .map_err(js_error)?
        .unchecked_into();
    link.set_href(&url);
    link.set_download(&path.file_name().unwrap_or_default().to_string_lossy());
    link.click();
    Url::revoke_object_url(&url).map_err(js_error)
}

/// The URL stays valid for the life of the page: the tab may still be
/// loading it.
pub fn show(path: &Path) -> io::Result<()> {
    let mime = match path.extension().and_then(|e| e.to_str()) {
        Some("pdf") => "application/pdf",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    };
    let url = blob_url(path, mime)?;
    web_sys::window()
        .ok_or_else(|| io::Error::other("no window"))?
        .open_with_url_and_target(&url, "_blank")
        .map_err(js_error)?
        .ok_or_else(|| io::Error::other("the browser blocked the new tab"))?;
    Ok(())
}

/// A URL for the file at `path` as `mime`.
fn blob_url(path: &Path, mime: &str) -> io::Result<String> {
    let bytes = read(path)?;
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes.as_slice()));
    let options = BlobPropertyBag::new();
    options.set_type(mime);
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options).map_err(js_error)?;
    Url::create_object_url_with_blob(&blob).map_err(js_error)
}

fn document() -> io::Result<web_sys::Document> {
    web_sys::window()
        .and_then(|w| w.document())
        .ok_or_else(|| io::Error::other("no document"))
}

fn js_error(e: JsValue) -> io::Error {
    io::Error::other(e.as_string().unwrap_or_else(|| format!("{e:?}")))
}
