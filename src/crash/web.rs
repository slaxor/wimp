// SPDX-License-Identifier: GPL-3.0-only
//! Crash reports in the browser: the page cannot start a second program,
//! so a crash leaves a note on the page and the report is offered above
//! the windows when the page is loaded again
//! ([`crate::frontend`] shows it).

use std::io;

use super::{Destination, Setup};
use crate::store::Shared;

/// Nothing to do before the page is built.
pub(super) fn init(_setup: &Setup) {}

/// Puts a note on the page: the program has stopped.
pub(super) fn crashed() {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let (Ok(note), Some(body)) = (document.create_element("p"), document.body()) else {
        return;
    };
    note.set_id("wimp-crashed");
    note.set_text_content(Some(&format!(
        "{} has stopped because of a bug. Reload the page to see the report and send it.",
        super::app()
    )));
    if let Err(e) = body.prepend_with_node_1(&note) {
        web_sys::console::error_1(&e);
    }
}

/// The browser, as it introduces itself.
pub(super) fn system() -> String {
    web_sys::window()
        .and_then(|w| w.navigator().user_agent().ok())
        .unwrap_or_else(|| "(browser unknown)".into())
}

/// Stores `body` as `key` in the bucket of `to`.
pub(super) fn upload(to: &Destination, key: &str, body: &[u8]) -> io::Result<()> {
    let bucket = Shared {
        endpoint: to.endpoint.into(),
        bucket: to.bucket.into(),
        prefix: String::new(),
        region: to.region.into(),
        access_key: to.access_key.into(),
        secret_key: to.secret_key.into(),
    };
    bucket.put(key, body)
}
