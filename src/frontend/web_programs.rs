// SPDX-License-Identifier: GPL-3.0-only
//! Programs, above the windows: what `wimp-agent` on the user's
//! computer is for and where to get it (see [`crate::program`]).

use wasm_bindgen::JsValue;
use web_sys::{Document, Event, HtmlAnchorElement, HtmlElement};

use super::{button, element, listen};
use crate::program::{forget_agent, is_guest};

/// Where the desktop page has the agent's packages.
const GET_AGENT: &str = "/wimp-agent/";
const WHAT_FOR: [&str; 3] = [
    "Some things take a program on your own computer: LilyPond to engrave a \
     score, nmap to look around your network. Pages in a browser cannot start \
     programs, so wimp-agent, which you install, does it for them.",
    "It asks you before a page runs a program for the first time, and your \
     browser asks whether this page may reach your computer. The program's \
     input and output go between this page and your computer, nowhere else.",
    "Everything else here works without it.",
];

/// The explanation, folded away, with a link to the agent and a button
/// to forget what the user allowed. Guests of a shared session cannot
/// run programs and get neither.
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
    form.append_with_node_1(&summary)?;
    for text in WHAT_FOR {
        let paragraph = element::<HtmlElement>(document, "p")?;
        paragraph.set_text_content(Some(text));
        form.append_with_node_1(&paragraph)?;
    }
    let get = element::<HtmlAnchorElement>(document, "a")?;
    get.set_href(GET_AGENT);
    get.set_target("_blank");
    get.set_text_content(Some("Get wimp-agent"));
    let forget = button(document, "Forget")?;
    forget.set_title("Forget what you allowed: wimp-agent asks again");
    form.append_with_node_2(&get, &forget)?;
    bar.append_with_node_1(&form)?;

    let shown = status.clone();
    listen(&forget, "click", move |_: Event| {
        shown.set_text_content(Some(&match forget_agent() {
            Ok(()) => "Forgotten: wimp-agent asks again".to_owned(),
            Err(e) => format!("Programs: {e}"),
        }));
    })
}
