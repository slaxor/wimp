// SPDX-License-Identifier: GPL-3.0-only
//! RISC OS filetypes on other filesystems, kept as a `,xxx` suffix on the
//! name the way HostFS, NFS and unzip on RISC OS do: `logo,aff` is a
//! DrawFile (&AFF).
//!
//! ```
//! use std::path::Path;
//! use wimp::filetype;
//!
//! assert_eq!(filetype::of(Path::new("logo,aff")), Some(0xaff));
//! assert_eq!(filetype::of(Path::new("logo.svg")), None);
//! assert_eq!(filetype::with(Path::new("logo"), 0xaff), Path::new("logo,aff"));
//! assert_eq!(filetype::with(Path::new("logo,fff"), 0xaff), Path::new("logo,aff"));
//! ```

use std::path::{Path, PathBuf};

/// The filetype in `path`'s `,xxx` suffix.
pub fn of(path: &Path) -> Option<u16> {
    let (_, suffix) = split(path)?;
    u16::from_str_radix(suffix, 16).ok()
}

/// `path` with its `,xxx` suffix set to `filetype`, added if missing.
pub fn with(path: &Path, filetype: u16) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = split(path).map_or(name.as_str(), |(stem, _)| stem);
    path.with_file_name(format!("{stem},{filetype:03x}"))
}

fn split(path: &Path) -> Option<(&str, &str)> {
    let name = path.file_name()?.to_str()?;
    let (stem, suffix) = name.rsplit_once(',')?;
    let hex = suffix.len() == 3 && suffix.bytes().all(|b| b.is_ascii_hexdigit());
    (hex && !stem.is_empty()).then_some((stem, suffix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes() {
        let cases = [
            ("logo,aff", Some(0xAFF), "logo,aff"),
            ("dir/logo,AFF", Some(0xAFF), "dir/logo,aff"),
            ("notes,fff", Some(0xFFF), "notes,aff"),
            ("logo", None, "logo,aff"),
            ("a,b,aff", Some(0xAFF), "a,b,aff"),
            ("logo.svg", None, "logo.svg,aff"),
            ("x,zzz", None, "x,zzz,aff"),
            (",aff", None, ",aff,aff"),
        ];
        for (name, want_type, want_path) in cases {
            let path = Path::new(name);
            assert_eq!(of(path), want_type, "{name}");
            assert_eq!(with(path, 0xAFF), PathBuf::from(want_path), "{name}");
        }
    }
}
