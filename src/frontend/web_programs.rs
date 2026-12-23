// SPDX-License-Identifier: GPL-3.0-only
//! The Programs form above the windows: connects the page to
//! `wimp-agent` on the user's computer (see [`crate::program`]).

use wasm_bindgen::JsValue;
use web_sys::{Document, Event, HtmlElement, HtmlInputElement};

use super::{button, element, listen};
use crate::program::{forget_agent, is_guest, meet_agent};

/// The form, folded away: the agent's key, and whether it works. The
/// click on Connect is also when the browser asks for its permission.
/// Guests of a shared session get none.
pub fn add_form(
    document: &Document,
    bar: &HtmlElement,
    status: &HtmlElement,
) -> Result<(), JsValue> {
    if is_guest() {
        return Ok(());
    }
    let form = element::<HtmlElement>(document, "details")?;
    form.set_id("wimp-programs");
    let summary = element::<HtmlElement>(document, "summary")?;
    summary.set_text_content(Some("Programs"));
    let key = element::<HtmlInputElement>(document, "input")?;
    key.set_type("password");
    key.set_placeholder("key from wimp-agent --key");
    let connect = button(document, "Connect")?;
    let forget = button(document, "Forget")?;
    form.append_with_node_4(&summary, &key, &connect, &forget)?;
    bar.append_with_node_1(&form)?;

    let (shown, typed) = (status.clone(), key);
    listen(&connect, "click", move |_: Event| {
        shown.set_text_content(Some("Asking wimp-agent\u{2026}"));
        let shown = shown.clone();
        meet_agent(&typed.value(), move |met| {
            shown.set_text_content(Some(&match met {
                Ok(programs) if programs.is_empty() => "wimp-agent runs no programs yet".into(),
                Ok(programs) => format!("On this computer: {}", programs.join(", ")),
                Err(why) => format!("Programs: {why}"),
            }));
        });
    })?;
    let shown = status.clone();
    listen(&forget, "click", move |_: Event| {
        shown.set_text_content(Some(&match forget_agent() {
            Ok(()) => "Key forgotten: this browser runs no programs".to_owned(),
            Err(e) => format!("Programs: {e}"),
        }));
    })
}
