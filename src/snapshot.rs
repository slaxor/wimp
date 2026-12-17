// SPDX-License-Identifier: GPL-3.0-only
//! What a window on a document keeps of itself to come back after the
//! page reloads (see [`crate::app::View::snapshot`]): the file it shows,
//! whether it has unsaved changes and the document's bytes. The bytes
//! are always there, saved or not, so a snapshot stands on its own.
//!
//! ```
//! use std::path::PathBuf;
//! use wimp::snapshot::Document;
//!
//! let kept = Document {
//!     path: Some(PathBuf::from("/home/notes,fff")),
//!     modified: true,
//!     bytes: b"Hello".to_vec(),
//! };
//! assert_eq!(Document::parse(&kept.to_bytes()), Some(kept));
//! ```

use std::path::PathBuf;

const MODIFIED: u8 = b'*';
const SAVED: u8 = b'-';

/// A document as a window keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    /// The file the document was opened from or saved to, if any.
    pub path: Option<PathBuf>,
    /// The document differs from the file.
    pub modified: bool,
    /// The document as the application writes it to a file.
    pub bytes: Vec<u8>,
}

impl Document {
    /// One line, `*` or `-` and the path, then the bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![if self.modified { MODIFIED } else { SAVED }];
        if let Some(path) = &self.path {
            out.extend(path.to_string_lossy().as_bytes());
        }
        out.push(b'\n');
        out.extend(&self.bytes);
        out
    }

    /// The document [`Document::to_bytes`] wrote; None for anything else.
    pub fn parse(bytes: &[u8]) -> Option<Document> {
        let (&mark, rest) = bytes.split_first()?;
        let newline = rest.iter().position(|&b| b == b'\n')?;
        let path = std::str::from_utf8(&rest[..newline]).ok()?;
        let modified = match mark {
            MODIFIED => true,
            SAVED => false,
            _ => return None,
        };
        Some(Document {
            path: (!path.is_empty()).then(|| PathBuf::from(path)),
            modified,
            bytes: rest[newline + 1..].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(path: Option<&str>, modified: bool, bytes: &[u8]) -> Document {
        Document {
            path: path.map(PathBuf::from),
            modified,
            bytes: bytes.to_vec(),
        }
    }

    #[test]
    fn documents_come_back_as_they_were() {
        let cases = [
            doc(None, false, b""),
            doc(None, true, b"untitled"),
            doc(Some("/home/a,aff"), false, b"\x00\xff\n\nlines\n"),
            doc(Some("/home/with space/b"), true, b""),
        ];
        for want in cases {
            assert_eq!(
                Document::parse(&want.to_bytes()),
                Some(want.clone()),
                "{want:?}"
            );
        }
    }

    #[test]
    fn anything_else_is_none() {
        let cases: [&[u8]; 4] = [b"", b"-no newline", b"?/home/a\nbytes", b"-\xff\xfe\n"];
        for bytes in cases {
            assert_eq!(Document::parse(bytes), None, "{bytes:?}");
        }
    }
}
