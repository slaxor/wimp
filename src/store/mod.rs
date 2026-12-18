// SPDX-License-Identifier: GPL-3.0-only
//! The files applications keep: the filesystem natively, the browser's
//! local storage on the web. The functions are the same for both; the
//! browser adds that a saved file can be handed out with [`download`].
//!
//! ```
//! use wimp::store;
//!
//! let dir = std::env::temp_dir().join(format!("wimp-doc-{}", std::process::id()));
//! store::create_dir_all(&dir)?;
//! let file = dir.join("hello,fff");
//! store::write(&file, "Hello")?;
//! assert_eq!(store::read_to_string(&file)?, "Hello");
//! let names: Vec<_> = store::list(&dir)?.into_iter().map(|e| e.name).collect();
//! assert_eq!(names, ["hello,fff"]);
//! store::remove_file(&file)?;
//! assert!(!store::exists(&file));
//! # std::fs::remove_dir(&dir)?;
//! # Ok::<(), std::io::Error>(())
//! ```

#[cfg_attr(not(target_arch = "wasm32"), path = "native.rs")]
#[cfg_attr(target_arch = "wasm32", path = "web/mod.rs")]
pub(crate) mod backend;
#[cfg(any(test, target_arch = "wasm32"))]
mod lending;
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) mod mounts;
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) mod multipart;
#[cfg(any(test, target_arch = "wasm32"))]
mod s3;
#[cfg(any(test, target_arch = "wasm32", feature = "winit"))]
pub(crate) mod sigv4;

#[cfg(target_arch = "wasm32")]
pub use mounts::{Mount, Mounts};
#[cfg(target_arch = "wasm32")]
pub use s3::Shared;

/// The browser's mount table: which top-level directories are buckets.
/// The problems, with their lines, if the file does not read.
#[cfg(target_arch = "wasm32")]
pub fn mounts() -> Result<Mounts, Vec<String>> {
    backend::shared::mounts()
}

/// Host of a shared session: the mounts guests may use, and how.
#[cfg(target_arch = "wasm32")]
pub fn lent_mounts() -> Vec<(String, crate::share::Mode)> {
    backend::lent_mounts()
}

/// Host: what a guest may have of the directory `dir`.
#[cfg(target_arch = "wasm32")]
pub fn lend(dir: &str) -> crate::share::Grant {
    backend::lend(dir)
}

/// Guest of a shared session: the host lends `mounts` now, none once
/// the session ends.
#[cfg(target_arch = "wasm32")]
pub fn borrow(mounts: Vec<(String, crate::share::Mode)>) {
    backend::lent::offered(mounts);
}

/// Guest: the mounts the host lends now.
#[cfg(target_arch = "wasm32")]
pub fn borrowed() -> Vec<(String, crate::share::Mode)> {
    backend::lent::mounts()
}

/// Guest: the host's answer came; the directory it is for.
#[cfg(target_arch = "wasm32")]
pub fn granted(grant: crate::share::Grant) -> PathBuf {
    backend::lent::granted(grant)
}

/// Guest: the directories to ask the host for.
#[cfg(target_arch = "wasm32")]
pub fn take_asks() -> Vec<String> {
    backend::lent::take_asks()
}

/// Makes `mounts` the browser's mount table.
#[cfg(target_arch = "wasm32")]
pub fn set_mounts(mounts: &Mounts) -> io::Result<()> {
    backend::shared::save_mounts(mounts)
}

/// Where the browser keeps its mount table, a file like any other: it
/// can be downloaded, and edited.
#[cfg(target_arch = "wasm32")]
pub const MOUNTS_FILE: &str = backend::shared::FILE;

use std::io;
use std::path::{Path, PathBuf};

/// Bytes as the characters U+0000 to U+00FF, one per byte: how the
/// browser's text-only storage keeps them.
#[cfg(any(target_arch = "wasm32", feature = "winit"))]
pub(crate) fn as_chars(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// An upload to a mount begun and not finished: choosing the
/// same file again for the same directory continues it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    /// The file's name in the directory.
    pub name: String,
    /// The bytes already there.
    pub uploaded: u64,
    /// The file's size.
    pub size: u64,
}

/// The unfinished uploads to `dir`: only the browser's mounts have any.
pub fn unfinished_uploads(dir: impl AsRef<Path>) -> Vec<Unfinished> {
    backend::unfinished_uploads(dir.as_ref())
}

/// Gives up the unfinished upload to `path`; the server drops its parts.
pub fn abandon_upload(path: impl AsRef<Path>) -> io::Result<()> {
    backend::abandon_upload(path.as_ref())
}

/// The largest file that can be stored in `dir`, in bytes: in the
/// browser, what local storage or a mount takes.
#[cfg(target_arch = "wasm32")]
pub(crate) fn largest_file(dir: &Path) -> u64 {
    backend::largest_file(dir)
}

/// Whether a file of `size` bytes fits in `largest`: else why not, for
/// the user.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn fits(name: &str, size: u64, largest: u64) -> Result<(), String> {
    if size <= largest {
        return Ok(());
    }
    let mb = |bytes: u64| bytes.div_ceil(1024 * 1024);
    Err(format!(
        "{name}: {} MB, more than the {} MB that fit there",
        mb(size),
        mb(largest)
    ))
}

/// The bytes [`as_chars`] made; None if a character is above U+00FF.
#[cfg(any(target_arch = "wasm32", feature = "winit"))]
pub(crate) fn from_chars(text: &str) -> Option<Vec<u8>> {
    text.chars().map(|c| u8::try_from(c).ok()).collect()
}

/// A directory entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The file or directory name, without the path.
    pub name: String,
    /// Whether it is a directory.
    pub dir: bool,
}

/// The bytes of the file at `path`.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    backend::read(path.as_ref())
}

/// The file at `path` as UTF-8 text.
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Replaces the file at `path` with `bytes`.
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    backend::write(path.as_ref(), bytes.as_ref())
}

/// Makes the directory `path` and the ones above it.
pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    backend::create_dir_all(path.as_ref())
}

/// Removes the file at `path`.
pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    backend::remove_file(path.as_ref())
}

/// Removes the empty directory at `path`.
pub fn remove_dir(path: impl AsRef<Path>) -> io::Result<()> {
    backend::remove_dir(path.as_ref())
}

/// Removes the file or directory at `path`, with everything in it.
pub fn remove_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    if !is_dir(path) {
        return remove_file(path);
    }
    for entry in list(path)? {
        remove_all(path.join(&entry.name))?;
    }
    remove_dir(path)
}

/// Copies the file or directory `from`, with everything in it, to `to`,
/// which must not exist yet.
pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (from.as_ref(), to.as_ref());
    check_target(from, to)?;
    copy_unchecked(from, to)
}

fn copy_unchecked(from: &Path, to: &Path) -> io::Result<()> {
    if !is_dir(from) {
        return write(to, read(from)?);
    }
    create_dir_all(to)?;
    for entry in list(from)? {
        copy_unchecked(&from.join(&entry.name), &to.join(&entry.name))?;
    }
    Ok(())
}

/// Moves the file or directory `from` to `to`, which must not exist
/// yet: renamed where the backend can, else copied and removed (from
/// one filesystem to another, into or out of the browser's shared
/// space).
pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (from.as_ref(), to.as_ref());
    check_target(from, to)?;
    match backend::rename(from, to) {
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::CrossesDevices | io::ErrorKind::Unsupported
            ) =>
        {
            copy_unchecked(from, to)?;
            remove_all(from)
        }
        done => done,
    }
}

/// Whether `from` can go to `to`: it exists, `to` does not, and `to` is
/// not inside `from`.
fn check_target(from: &Path, to: &Path) -> io::Result<()> {
    if !exists(from) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{}: not found", from.display()),
        ));
    }
    if exists(to) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{}: already exists", to.display()),
        ));
    }
    if to.starts_with(from) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is inside {}", to.display(), from.display()),
        ));
    }
    Ok(())
}

/// The entries of the directory `dir`, in no particular order.
pub fn list(dir: impl AsRef<Path>) -> io::Result<Vec<Entry>> {
    backend::list(dir.as_ref())
}

/// Whether `path` is a directory.
pub fn is_dir(path: impl AsRef<Path>) -> bool {
    backend::is_dir(path.as_ref())
}

/// Whether `path` is a file.
pub fn is_file(path: impl AsRef<Path>) -> bool {
    backend::is_file(path.as_ref())
}

/// Whether there is a file or directory at `path`.
pub fn exists(path: impl AsRef<Path>) -> bool {
    is_file(&path) || is_dir(&path)
}

/// The user's home directory.
pub fn home() -> Option<PathBuf> {
    backend::home()
}

/// The directory relative paths start from.
pub fn current_dir() -> Option<PathBuf> {
    backend::current_dir()
}

/// Hands the saved file at `path` to the user: in the browser as a
/// download. Natively, and in the browser's mounts, it already is
/// where the user keeps files, so nothing happens.
pub fn download(path: impl AsRef<Path>) -> io::Result<()> {
    backend::download(path.as_ref())
}

/// Opens the file at `path` in a new browser tab, where a PDF can be
/// printed. Browser only: natively applications run their own commands.
#[cfg(target_arch = "wasm32")]
pub fn show(path: impl AsRef<Path>) -> io::Result<()> {
    backend::show(path.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uploads_fit_or_say_why_not() {
        const MB: u64 = 1024 * 1024;
        let cases = [
            (4 * MB, 5 * MB, Ok(())),
            (5 * MB, 5 * MB, Ok(())),
            (
                5 * MB + 1,
                5 * MB,
                Err("big: 6 MB, more than the 5 MB that fit there".to_owned()),
            ),
            (
                3 * 1024 * MB,
                256 * MB,
                Err("big: 3072 MB, more than the 256 MB that fit there".to_owned()),
            ),
        ];
        for (size, largest, want) in cases {
            assert_eq!(fits("big", size, largest), want, "{size} in {largest}");
        }
    }

    #[test]
    fn files_and_directories() {
        let root = std::env::temp_dir().join(format!("wimp-store-{}", std::process::id()));
        let sub = root.join("sub");
        create_dir_all(&sub).expect("directories");
        write(sub.join("a,aff"), b"Draw").expect("write");
        let cases = [
            (root.clone(), true, false),
            (sub.clone(), true, false),
            (sub.join("a,aff"), false, true),
            (sub.join("missing"), false, false),
        ];
        for (path, dir, file) in cases {
            assert_eq!(is_dir(&path), dir, "{} is a directory", path.display());
            assert_eq!(is_file(&path), file, "{} is a file", path.display());
            assert_eq!(exists(&path), dir || file, "{} exists", path.display());
        }
        assert_eq!(read_to_string(sub.join("a,aff")).expect("read"), "Draw");
        let entries = list(&root).expect("list");
        assert_eq!(
            entries,
            [Entry {
                name: "sub".into(),
                dir: true
            }]
        );
        remove_file(sub.join("a,aff")).expect("remove");
        assert!(!exists(sub.join("a,aff")));
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    /// A fresh directory with `a/b,fff` ("B") and `c,fff` ("C").
    fn tree(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("wimp-{name}-{}", std::process::id()));
        if root.exists() {
            std::fs::remove_dir_all(&root).expect("stale tree");
        }
        create_dir_all(root.join("a")).expect("a");
        write(root.join("a/b,fff"), "B").expect("a/b");
        write(root.join("c,fff"), "C").expect("c");
        root
    }

    #[test]
    fn copies_and_moves_files_and_directories() {
        type Op = fn(&Path, &Path) -> io::Result<()>;
        let copy_op: Op = |f, t| copy(f, t);
        let move_op: Op = |f, t| rename(f, t);
        let cases: [(&str, Op, &str, &str, bool); 4] = [
            ("copy-file", copy_op, "c,fff", "d,fff", true),
            ("copy-dir", copy_op, "a", "e", true),
            ("move-file", move_op, "c,fff", "a/c,fff", false),
            ("move-dir", move_op, "a", "e", false),
        ];
        for (name, op, from, to, kept) in cases {
            let root = tree(name);
            op(&root.join(from), &root.join(to)).expect(name);
            assert_eq!(exists(root.join(from)), kept, "{name}: source");
            let copied = if is_dir(root.join(to)) {
                root.join(to).join("b,fff")
            } else {
                root.join(to)
            };
            assert!(is_file(&copied), "{name}: {} there", copied.display());
            std::fs::remove_dir_all(&root).expect("cleanup");
        }
    }

    #[test]
    fn refuses_what_would_lose_or_loop() {
        let cases = [
            ("c,fff", "a", io::ErrorKind::AlreadyExists),
            ("missing", "x", io::ErrorKind::NotFound),
            ("a", "a/inside", io::ErrorKind::InvalidInput),
        ];
        let root = tree("refuse");
        for (from, to, kind) in cases {
            let (from, to) = (root.join(from), root.join(to));
            assert_eq!(
                copy(&from, &to).map_err(|e| e.kind()),
                Err(kind),
                "copy {from:?}"
            );
            assert_eq!(
                rename(&from, &to).map_err(|e| e.kind()),
                Err(kind),
                "move {from:?}"
            );
        }
        assert_eq!(
            read_to_string(root.join("a/b,fff")).expect("untouched"),
            "B"
        );
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn removes_directories_empty_or_whole() {
        let root = tree("remove");
        assert_eq!(
            remove_dir(root.join("a")).map_err(|e| e.kind()),
            Err(io::ErrorKind::DirectoryNotEmpty)
        );
        remove_all(root.join("a")).expect("whole");
        remove_all(root.join("c,fff")).expect("a file");
        assert_eq!(list(&root).expect("list"), []);
        remove_dir(&root).expect("empty");
        assert!(!exists(&root));
    }
}
