// SPDX-License-Identifier: GPL-3.0-only
//! Stand-in for platforms without Unix sockets, where sway cannot run:
//! never connected, so windows are focused through winit.

use std::io;

/// Never exists; see the Unix version.
pub(super) struct Sway;

impl Sway {
    /// Always `None`.
    pub(super) fn from_env(_app: &str) -> Option<Sway> {
        None
    }

    /// Never called.
    pub(super) fn mark_focused(&self, _n: u64) -> io::Result<()> {
        Ok(())
    }

    /// Never called.
    pub(super) fn focus(&self, _n: u64) -> io::Result<()> {
        Ok(())
    }

    /// Never called.
    pub(super) fn origin(&self, _n: u64) -> io::Result<(i32, i32)> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
