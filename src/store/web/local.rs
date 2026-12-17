// SPDX-License-Identifier: GPL-3.0-only
//! Files in the browser's local storage: one item per file and per
//! directory, keyed by the path. A file's bytes are kept as the
//! characters U+0000 to U+00FF, one per byte. The home directory always
//! exists.

use std::io;
use std::path::Path;

use web_sys::Storage;

use super::js_error;
use crate::store::{self, Entry};

const FILE: &str = "wimp:file:";
const DIR: &str = "wimp:dir:";
const NOTE: &str = "wimp:note:";
pub const HOME: &str = "/home";

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let text = storage()?
        .get_item(&key(FILE, path))
        .map_err(js_error)?
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    store::from_chars(&text).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a file"))
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        create_dir_all(parent)?;
    }
    storage()?
        .set_item(&key(FILE, path), &store::as_chars(bytes))
        .map_err(|_| io::Error::new(io::ErrorKind::StorageFull, "browser storage full"))
}

pub fn create_dir_all(path: &Path) -> io::Result<()> {
    let storage = storage()?;
    for dir in path.ancestors().filter(|d| d.parent().is_some()) {
        storage.set_item(&key(DIR, dir), "").map_err(js_error)?;
    }
    Ok(())
}

pub fn remove_file(path: &Path) -> io::Result<()> {
    if !is_file(path) {
        return Err(io::ErrorKind::NotFound.into());
    }
    storage()?.remove_item(&key(FILE, path)).map_err(js_error)
}

/// The home directory and the root stay.
pub fn remove_dir(path: &Path) -> io::Result<()> {
    if !is_dir(path) {
        return Err(io::ErrorKind::NotFound.into());
    }
    if path.parent().is_none() || path == Path::new(HOME) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} stays", path.display()),
        ));
    }
    if !list(path)?.is_empty() {
        return Err(io::ErrorKind::DirectoryNotEmpty.into());
    }
    storage()?.remove_item(&key(DIR, path)).map_err(js_error)
}

/// A note kept in local storage beside the files, e.g. an unfinished
/// upload: none of the store's files or directories.
pub fn note(name: &str) -> Option<String> {
    storage()
        .ok()?
        .get_item(&format!("{NOTE}{name}"))
        .ok()
        .flatten()
}

pub fn keep_note(name: &str, text: &str) -> io::Result<()> {
    storage()?
        .set_item(&format!("{NOTE}{name}"), text)
        .map_err(|_| io::Error::new(io::ErrorKind::StorageFull, "browser storage full"))
}

pub fn drop_note(name: &str) {
    if let Ok(storage) = storage() {
        let _ = storage.remove_item(&format!("{NOTE}{name}"));
    }
}

/// The texts of the notes whose names start with `prefix`.
pub fn notes(prefix: &str) -> Vec<String> {
    let Ok(storage) = storage() else {
        return Vec::new();
    };
    let wanted = format!("{NOTE}{prefix}");
    let count = storage.length().unwrap_or(0);
    (0..count)
        .filter_map(|i| storage.key(i).ok().flatten())
        .filter(|key| key.starts_with(&wanted))
        .filter_map(|key| storage.get_item(&key).ok().flatten())
        .collect()
}

pub fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    if !is_dir(dir) {
        return Err(io::ErrorKind::NotFound.into());
    }
    let storage = storage()?;
    let count = storage.length().map_err(js_error)?;
    Ok((0..count)
        .filter_map(|i| storage.key(i).ok().flatten())
        .filter_map(|key| entry(&key, dir))
        .collect())
}

pub fn is_dir(path: &Path) -> bool {
    path.parent().is_none() || has(DIR, path)
}

pub fn is_file(path: &Path) -> bool {
    has(FILE, path)
}

/// The entry `key` names if it is directly in `dir`.
fn entry(key: &str, dir: &Path) -> Option<Entry> {
    let (path, is_dir) = match (key.strip_prefix(FILE), key.strip_prefix(DIR)) {
        (Some(path), _) => (Path::new(path), false),
        (_, Some(path)) => (Path::new(path), true),
        _ => return None,
    };
    if path.parent() != Some(dir) {
        return None;
    }
    Some(Entry {
        name: path.file_name()?.to_string_lossy().into_owned(),
        dir: is_dir,
    })
}

fn has(prefix: &str, path: &Path) -> bool {
    storage().is_ok_and(|s| s.get_item(&key(prefix, path)).ok().flatten().is_some())
}

fn key(prefix: &str, path: &Path) -> String {
    format!("{prefix}{}", path.display())
}

/// Local storage, with the home directory in it.
fn storage() -> io::Result<Storage> {
    let storage = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "no browser storage"))?;
    let home = key(DIR, Path::new(HOME));
    if storage.get_item(&home).ok().flatten().is_none() {
        storage.set_item(&home, "").map_err(js_error)?;
    }
    Ok(storage)
}
