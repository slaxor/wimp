// SPDX-License-Identifier: GPL-3.0-only
//! Sharing in the browser: the page's Share controls, the owner kept in
//! local storage, the connection to the relay (a WebSocket on the page's
//! own host, `/relay/<id>/<app>`) and random numbers for the keys.

use std::cell::RefCell;

use js_sys::{ArrayBuffer, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    BinaryType, CloseEvent, CustomEvent, CustomEventInit, Document, Event, HtmlElement,
    HtmlInputElement, MessageEvent, WebSocket,
};
use winit::event_loop::EventLoopProxy;

use super::{button, document, element, listen, local_storage, report};
use crate::frontend::sharing::summary;
use crate::frontend::{Net, Role, Wake};
use crate::share::{Guest, Owner};

/// The owner of the page's shared session, in local storage.
const OWNER: &str = "wimp:share";
/// What the Share controls send the applications on the page.
const SHARE_EVENT: &str = "wimp-share";
const STATUS: &str = "wimp-share-status";

thread_local! {
    /// Wakes this application's event loop from page events.
    static PROXY: RefCell<Option<EventLoopProxy<Wake>>> = const { RefCell::new(None) };
}

/// Lets page events reach the event loop through `proxy`, the Share
/// controls among them.
pub fn wake_with(proxy: EventLoopProxy<Wake>) -> Result<(), JsValue> {
    PROXY.with(|p| p.replace(Some(proxy)));
    let document = document().ok_or("no document")?;
    listen(&document, SHARE_EVENT, |event: CustomEvent| {
        wake(Wake::Share(
            event.detail().as_string().as_deref() == Some("start"),
        ));
    })
}

pub(super) fn wake(wake: Wake) {
    let sent = PROXY.with(|p| p.borrow().as_ref().map(|proxy| proxy.send_event(wake)));
    if !matches!(sent, Some(Ok(()))) {
        report("sharing: the application has stopped");
    }
}

/// A guest on a session link's page; else the owner, if sharing.
pub fn role() -> Role {
    let location = web_sys::window().map(|w| w.location());
    let path = location.as_ref().and_then(|l| l.pathname().ok());
    let hash = location.as_ref().and_then(|l| l.hash().ok());
    if let (Some(path), Some(hash)) = (path, hash)
        && let Some(guest) = Guest::from_location(&path, &hash)
    {
        return Role::Guest(guest);
    }
    owner().map_or(Role::Alone, Role::Owner)
}

/// The owner kept on this site, if the Share button was pressed.
pub fn owner() -> Option<Owner> {
    Owner::parse(&local_storage()?.get_item(OWNER).ok()??)
}

/// A nonce for sealing.
pub fn nonce() -> [u8; 12] {
    random()
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    let crypto = web_sys::window().and_then(|w| w.crypto().ok());
    crypto
        .map(|c| c.get_random_values_with_u8_array(&mut bytes))
        .expect("the browser has crypto.getRandomValues")
        .expect("crypto.getRandomValues fills 64 bytes");
    bytes
}

/// Notes `app`'s standing in the session (see `Standing`) on the bar's
/// status line, which then tells the best of all applications' there.
pub fn share_status(app: &str, standing: &str) {
    let Some(status) = document().and_then(|d| d.get_element_by_id(STATUS)) else {
        return;
    };
    if let Err(e) = status.set_attribute(&format!("data-{app}"), standing) {
        web_sys::console::error_1(&e);
    }
    let standings: Vec<String> = status
        .get_attribute_names()
        .iter()
        .filter_map(|name| name.as_string())
        .filter(|name| name.starts_with("data-"))
        .filter_map(|name| status.get_attribute(&name))
        .collect();
    let text = summary(standings.iter().map(String::as_str));
    status.set_text_content(Some(&text));
}

/// A connection to the relay; dropping it closes it.
pub struct Link {
    socket: WebSocket,
    _handlers: [Closure<dyn FnMut(JsValue)>; 3],
}

impl Link {
    pub fn send(&self, data: &[u8]) {
        if let Err(e) = self.socket.send_with_u8_array(data) {
            web_sys::console::error_1(&e);
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        if let Err(e) = self.socket.close() {
            web_sys::console::error_1(&e);
        }
    }
}

thread_local! {
    /// The host lock this tab asked for, and whether it holds it.
    static HOST_LOCK: std::cell::RefCell<Option<(String, bool)>> = const { std::cell::RefCell::new(None) };
}

/// Whether this tab may host `app` in session `id`. One tab of the
/// browser at a time: two would take the session from each other, the
/// guests dropped each time. The tab that asks first gets the lock (Web
/// Locks) and keeps it while it is open; the next one waits for it and
/// hears [`Wake::MayHost`] when it gets it. Without Web Locks every tab
/// may.
pub fn may_host(app: &str, id: &str) -> bool {
    let name = format!("wimp:host:{id}:{app}");
    let asked = HOST_LOCK.with_borrow(|lock| lock.clone());
    match asked {
        Some((held, true)) if held == name => return true,
        Some((asked, false)) if asked == name => return false,
        _ => {}
    }
    match ask_for_lock(&name) {
        Ok(()) => {
            HOST_LOCK.set(Some((name, false)));
            false
        }
        Err(e) => {
            web_sys::console::warn_1(
                &format!("{app}: sharing: no Web Locks ({e:?}), this tab hosts").into(),
            );
            true
        }
    }
}

/// `navigator.locks.request(name, held)`, where `held` notes the lock
/// and keeps it, by never ending.
fn ask_for_lock(name: &str) -> Result<(), JsValue> {
    let navigator = web_sys::window().ok_or("no window")?.navigator();
    let locks = js_sys::Reflect::get(&navigator, &"locks".into())?;
    let request: js_sys::Function = js_sys::Reflect::get(&locks, &"request".into())?.dyn_into()?;
    let named = name.to_owned();
    let held = Closure::once_into_js(move |_lock: JsValue| -> JsValue {
        HOST_LOCK.set(Some((named, true)));
        wake(Wake::MayHost);
        js_sys::Promise::new(&mut |_, _| {}).into()
    });
    request.call2(&locks, &name.into(), &held)?;
    Ok(())
}

/// Connects `app` to session `id`, as host with `proof`, else as guest.
/// What happens on it wakes the event loop as connection `number`.
pub fn connect(app: &str, id: &str, proof: Option<String>, number: u64) -> Result<Link, String> {
    let location = web_sys::window().ok_or("no window")?.location();
    let scheme = match location.protocol().map_err(js)?.as_str() {
        "https:" => "wss",
        _ => "ws",
    };
    let host = location.host().map_err(js)?;
    let role = if proof.is_some() { "?host" } else { "" };
    let socket =
        WebSocket::new(&format!("{scheme}://{host}/relay/{id}/{app}{role}")).map_err(js)?;
    socket.set_binary_type(BinaryType::Arraybuffer);

    let opened = socket.clone();
    let on_open = Closure::<dyn FnMut(JsValue)>::new(move |_| {
        if let Some(proof) = &proof
            && let Err(e) = opened.send_with_str(proof)
        {
            web_sys::console::error_1(&e);
        }
        wake(Wake::Net(number, Net::Open));
    });
    let on_message = Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
        let data = event.unchecked_into::<MessageEvent>().data();
        let net = match data.dyn_into::<ArrayBuffer>() {
            Ok(buffer) => Net::Data(Uint8Array::new(&buffer).to_vec()),
            Err(text) => match text.as_string() {
                Some(t) if t.starts_with("joined ") => Net::Joined,
                Some(t) if t.starts_with("left ") => Net::Left,
                _ => return,
            },
        };
        wake(Wake::Net(number, net));
    });
    let app = app.to_owned();
    let on_close = Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
        let event = event.unchecked_into::<CloseEvent>();
        web_sys::console::warn_1(
            &format!(
                "{app}: sharing: connection closed, code {} {}",
                event.code(),
                event.reason()
            )
            .into(),
        );
        wake(Wake::Net(number, Net::Closed));
    });
    socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
    Ok(Link {
        socket,
        _handlers: [on_open, on_message, on_close],
    })
}

fn js(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

/// The bar's part for sharing: on a guest's page what the session does;
/// else Share, and while shared the link, New link and Stop sharing.
pub fn add_share(document: &Document, bar: &HtmlElement) -> Result<(), JsValue> {
    let part = element::<HtmlElement>(document, "span")?;
    part.set_id("wimp-share");
    let status = element::<HtmlElement>(document, "span")?;
    status.set_id(STATUS);
    if matches!(role(), Role::Guest(_)) {
        part.append_with_node_1(&status)?;
        return bar.append_with_node_1(&part);
    }
    let controls = Controls {
        share: button(document, "Share")?.unchecked_into(),
        link: element::<HtmlInputElement>(document, "input")?,
        renew: button(document, "New link")?.unchecked_into(),
        stop: button(document, "Stop sharing")?.unchecked_into(),
    };
    controls.link.set_read_only(true);
    controls
        .link
        .set_title("Whoever has this link sees and edits your windows while you share");
    part.append_with_node_3(&controls.share, &controls.link, &controls.renew)?;
    part.append_with_node_2(&controls.stop, &status)?;
    bar.append_with_node_1(&part)?;
    controls.show(owner().as_ref());

    let link = controls.link.clone();
    listen(&controls.link, "click", move |_: Event| link.select())?;
    for (button, start) in [
        (controls.share.clone(), true),
        (controls.renew.clone(), true),
        (controls.stop.clone(), false),
    ] {
        let controls = controls.clone();
        listen(&button, "click", move |_: Event| controls.switch(start))?;
    }
    Ok(())
}

#[derive(Clone)]
struct Controls {
    share: HtmlElement,
    link: HtmlInputElement,
    renew: HtmlElement,
    stop: HtmlElement,
}

impl Controls {
    /// Shares with a new link, or stops sharing, for every application
    /// on the page.
    fn switch(&self, start: bool) {
        let owner = start.then(|| Owner::new(random()));
        let kept = local_storage().map(|storage| match &owner {
            Some(owner) => storage.set_item(OWNER, &owner.to_text()),
            None => storage.remove_item(OWNER),
        });
        if !matches!(kept, Some(Ok(()))) {
            return report("sharing needs the browser's local storage");
        }
        self.show(owner.as_ref());
        let detail = if start { "start" } else { "stop" };
        let init = CustomEventInit::new();
        init.set_detail(&JsValue::from_str(detail));
        let sent = CustomEvent::new_with_event_init_dict(SHARE_EVENT, &init)
            .and_then(|event| document().ok_or("no document".into()).map(|d| (d, event)))
            .and_then(|(d, event)| d.dispatch_event(&event));
        if let Err(e) = sent {
            web_sys::console::error_1(&e);
        }
    }

    fn show(&self, owner: Option<&Owner>) {
        let origin = web_sys::window().and_then(|w| w.location().origin().ok());
        let link = owner.zip(origin).map(|(o, origin)| o.link(&origin));
        self.share.set_hidden(link.is_some());
        self.link.set_hidden(link.is_none());
        self.renew.set_hidden(link.is_none());
        self.stop.set_hidden(link.is_none());
        self.link.set_value(link.as_deref().unwrap_or_default());
    }
}
