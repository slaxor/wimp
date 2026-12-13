//! The store in the browser: local storage, one item per file and per
//! directory, keyed by the path. A file's bytes are kept as the
//! characters U+0000 to U+00FF, one per byte. The home directory always
//! exists.

use std::io;
use std::path::{Path, PathBuf};

use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, Storage, Url};

use super::Entry;

const FILE: &str = "wimp:file:";
const DIR: &str = "wimp:dir:";
const HOME: &str = "/home";

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let text = storage()?
        .get_item(&key(FILE, path))
        .map_err(js_error)?
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    text.chars()
        .map(|c| {
            u8::try_from(c).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not a file"))
        })
        .collect()
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        create_dir_all(parent)?;
    }
    let text: String = bytes.iter().map(|&b| char::from(b)).collect();
    storage()?
        .set_item(&key(FILE, path), &text)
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

pub fn home() -> Option<PathBuf> {
    Some(PathBuf::from(HOME))
}

pub fn current_dir() -> Option<PathBuf> {
    home()
}

pub fn download(path: &Path) -> io::Result<()> {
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

fn js_error(e: JsValue) -> io::Error {
    io::Error::other(e.as_string().unwrap_or_else(|| format!("{e:?}")))
}
