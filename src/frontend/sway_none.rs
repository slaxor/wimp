//! Stand-in for platforms without Unix sockets, where sway cannot run:
//! never connected, so windows are focused through winit.

use std::io;

/// Never exists; see the Unix version.
pub struct Sway;

impl Sway {
    /// Always `None`.
    pub fn from_env(_app: &str) -> Option<Sway> {
        None
    }

    /// Never called.
    pub fn mark_focused(&self, _n: u64) -> io::Result<()> {
        Ok(())
    }

    /// Never called.
    pub fn focus(&self, _n: u64) -> io::Result<()> {
        Ok(())
    }
}
