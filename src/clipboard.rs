// SPDX-License-Identifier: GPL-3.0-only
//! Clipboard access, provided by the front end; [`Memory`] for tests and
//! for running without a system clipboard.
//!
//! ```
//! use wimp::clipboard::{Clipboard, Memory};
//!
//! let mut clipboard = Memory::default();
//! clipboard.set("copied".into());
//! assert_eq!(clipboard.get().as_deref(), Some("copied"));
//! ```

/// Text clipboard shared with other applications.
pub trait Clipboard {
    /// Current clipboard text, if any.
    fn get(&mut self) -> Option<String>;
    /// Replaces the clipboard text.
    fn set(&mut self, text: String);
}

/// A clipboard private to this process.
#[derive(Debug, Default)]
pub struct Memory(pub Option<String>);

impl Clipboard for Memory {
    fn get(&mut self) -> Option<String> {
        self.0.clone()
    }

    fn set(&mut self, text: String) {
        self.0 = Some(text);
    }
}
