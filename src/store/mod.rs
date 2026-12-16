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
mod backend;
#[cfg(any(test, target_arch = "wasm32"))]
mod s3;
#[cfg(any(test, target_arch = "wasm32", feature = "winit"))]
pub(crate) mod sigv4;

#[cfg(target_arch = "wasm32")]
pub use s3::Shared;

use std::io;
use std::path::{Path, PathBuf};

/// Bytes as the characters U+0000 to U+00FF, one per byte: how the
/// browser's text-only storage keeps them.
#[cfg(any(target_arch = "wasm32", feature = "winit"))]
pub(crate) fn as_chars(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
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
/// download. Natively, and in the browser's shared space, it already is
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
}
