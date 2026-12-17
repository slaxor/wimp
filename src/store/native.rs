// SPDX-License-Identifier: GPL-3.0-only
//! The store natively: the filesystem.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use super::Entry;

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    fs::read(path)
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)
}

pub fn create_dir_all(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

pub fn remove_file(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

/// Natively files are copied, not uploaded: nothing is unfinished.
pub fn unfinished_uploads(_dir: &Path) -> Vec<super::Unfinished> {
    Vec::new()
}

pub fn abandon_upload(_path: &Path) -> io::Result<()> {
    Err(io::ErrorKind::NotFound.into())
}

pub fn remove_dir(path: &Path) -> io::Result<()> {
    fs::remove_dir(path)
}

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

pub fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    Ok(fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| Entry {
            name: e.file_name().to_string_lossy().into_owned(),
            dir: e.path().is_dir(),
        })
        .collect())
}

pub fn is_dir(path: &Path) -> bool {
    path.is_dir()
}

pub fn is_file(path: &Path) -> bool {
    path.is_file()
}

pub fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

pub fn current_dir() -> Option<PathBuf> {
    env::current_dir().ok()
}

pub fn download(_path: &Path) -> io::Result<()> {
    Ok(())
}
