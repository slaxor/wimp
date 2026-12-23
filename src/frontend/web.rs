// SPDX-License-Identifier: GPL-3.0-only
//! The frontend in the browser: windows are canvases on the page, placed
//! and stacked here, since there is no window manager; messages go to
//! the console; the clipboard lives in local storage, so all applications
//! of the site share it, and what is copied goes to the system clipboard
//! as well. Pasting brings the system's in: Ctrl-V on a window is left
//! to the browser, whose `paste` event carries the text without asking
//! for permission, and then reaches the window. Above the windows an upload field and the page as
//! drop target bring files into the home directory of [`crate::store`],
//! and a form sets up its mounts. On a desktop page several
//! applications share the page: the first adds the bar, a `wimp-launch`
//! event asks one for a new window.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::convert::FromWasmAbi;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    ClipboardEvent, CustomEvent, CustomEventInit, Document, DragEvent, Event, File, FileList,
    FileReader, HtmlButtonElement, HtmlCanvasElement, HtmlElement, HtmlInputElement,
    HtmlTextAreaElement, KeyboardEvent,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalPosition;
use winit::error::EventLoopError;
use winit::event_loop::{EventLoop, EventLoopProxy};
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys, WindowExtWebSys};
use winit::window::{Window, WindowAttributes};

#[path = "web_programs.rs"]
mod programs;
#[path = "web_share.rs"]
mod share;

pub use share::{Link, connect, may_host, nonce, owner, role, share_status};
pub use store::{borrow, borrowed, granted, lend, lent_mounts, take_asks};

use super::session::Place;
use super::{Wake, keys};
use crate::canvas::Rect;
use crate::clipboard::Clipboard;
use crate::input::Input;
use crate::keymap::Stroke;
use crate::store::mounts::valid_name;
use crate::store::{self, Mount, Mounts, Shared};

/// What a desktop page sends to open a window (see `listen_for_launch`).
const LAUNCH_EVENT: &str = "wimp-launch";
/// What a desktop page sends to open a file, `{app, path}`.
const OPEN_EVENT: &str = "wimp-open";
/// What asks the desktop page to start an application and send it a
/// file, `{app, path}` (see [`open_with`]).
const RUN_EVENT: &str = "wimp-run";
/// The bar's id: one bar per page, however many applications run there.
const BAR: &str = "wimp-uploads";
/// Where the clipboard lives in local storage.
const CLIPBOARD: &str = "wimp:clipboard";
/// Space around the first window, in CSS pixels.
const MARGIN: f64 = 8.0;
/// New windows step down and right by this much, for this many windows.
const CASCADE_STEP: f64 = 24.0;
const CASCADE: usize = 10;

/// The fields of the mounts form: setting and placeholder.
const MOUNT_FIELDS: [(&str, &str); 7] = [
    ("name", "directory, e.g. shared"),
    ("endpoint", "https://objs.example.org"),
    ("bucket", "bucket"),
    ("prefix", "prefix in the bucket (optional)"),
    ("region", "garage"),
    ("access_key", "access key id"),
    ("secret_key", "secret key"),
];

/// The mounts form's fields, by setting.
type Fields = Rc<Vec<(&'static str, HtmlInputElement)>>;

thread_local! {
    /// Tells the event loop when uploaded files have arrived, or views
    /// have news.
    static WAKER: RefCell<Option<EventLoopProxy<Wake>>> = const { RefCell::new(None) };
}

/// Whether windows are kept across page reloads: in local storage.
pub const KEEPS_SESSION: bool = true;

/// Whether the application runs on after its last window closed: on a
/// desktop page its icon can open a new one.
pub const RUNS_WITHOUT_WINDOWS: bool = true;

pub fn run<A: ApplicationHandler<Wake> + 'static>(
    app_name: &str,
    app: A,
) -> Result<Option<A>, EventLoopError> {
    if !crate::crash::installed() {
        std::panic::set_hook(Box::new(|info| report(&info.to_string())));
    }
    let event_loop = EventLoop::with_user_event().build()?;
    WAKER.with_borrow_mut(|w| *w = Some(event_loop.create_proxy()));
    if let Err(e) = add_bar() {
        report(&format!("page: {e:?}"));
    }
    let woken = listen_for_launch(app_name, event_loop.create_proxy())
        .and_then(|()| listen_for_paste(event_loop.create_proxy()))
        .and_then(|()| listen_for_soft_keys(app_name, event_loop.create_proxy()))
        .and_then(|()| share::wake_with(event_loop.create_proxy()));
    if let Err(e) = woken {
        report(&format!("page: {e:?}"));
    }
    event_loop.spawn_app(app);
    Ok(None)
}

/// A desktop page asks a running application for a new window with a
/// `wimp-launch` event on the document, naming the application, and to
/// open a file with a `wimp-open` event, `{app, path}`.
fn listen_for_launch(app_name: &str, proxy: EventLoopProxy<Wake>) -> Result<(), JsValue> {
    let document = document().ok_or("no document")?;
    let (name, launch) = (app_name.to_owned(), proxy.clone());
    listen(&document, LAUNCH_EVENT, move |event: CustomEvent| {
        if event.detail().as_string().as_deref() == Some(name.as_str())
            && launch.send_event(Wake::Launch).is_err()
        {
            report(&format!("{name} has stopped"));
        }
    })?;
    let name = app_name.to_owned();
    listen(&document, OPEN_EVENT, move |event: CustomEvent| {
        let detail = event.detail();
        if text_in(&detail, "app").as_deref() != Some(name.as_str()) {
            return;
        }
        let Some(path) = text_in(&detail, "path") else {
            return report(&format!("{name}: {OPEN_EVENT} without a path"));
        };
        if proxy.send_event(Wake::Open(PathBuf::from(path))).is_err() {
            report(&format!("{name} has stopped"));
        }
    })
}

/// Asks the desktop page for `app` to open `path`: a `wimp-run` event
/// the page cancels when it knows `app`.
pub fn open_with(app: &str, path: &Path) -> io::Result<()> {
    let detail = js_sys::Object::new();
    let set = |key: &str, value: &str| js_sys::Reflect::set(&detail, &key.into(), &value.into());
    set("app", app).map_err(js_error)?;
    set("path", &path.to_string_lossy()).map_err(js_error)?;
    let init = CustomEventInit::new();
    init.set_detail(&detail);
    init.set_cancelable(true);
    let event = CustomEvent::new_with_event_init_dict(RUN_EVENT, &init).map_err(js_error)?;
    let document = document().ok_or_else(|| io::Error::other("no document"))?;
    let unanswered = document.dispatch_event(&event).map_err(js_error)?;
    if unanswered {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{app} is not on this page's desktop"),
        ));
    }
    Ok(())
}

/// The text in `object`'s field `key`, if it has one.
fn text_in(object: &JsValue, key: &str) -> Option<String> {
    js_sys::Reflect::get(object, &key.into()).ok()?.as_string()
}

fn js_error(e: JsValue) -> io::Error {
    io::Error::other(e.as_string().unwrap_or_else(|| format!("{e:?}")))
}

pub fn report(message: &str) {
    web_sys::console::error_1(&message.into());
}

pub fn named(attrs: WindowAttributes, _app: &str) -> WindowAttributes {
    attrs.with_append(true)
}

/// A menu's canvas: on the page, and the keyboard stays where it was.
pub fn menu_attributes(attrs: WindowAttributes) -> WindowAttributes {
    attrs.with_append(true).with_focusable(false)
}

/// The page's visible area, in physical pixels.
pub fn screen(_window: &Window) -> Option<Rect> {
    let page = web_sys::window()?;
    let ratio = page.device_pixel_ratio();
    let size = |v: Result<JsValue, JsValue>| v.ok()?.as_f64().map(|css| (css * ratio) as i32);
    Some(Rect::new(
        0,
        0,
        size(page.inner_width())?,
        size(page.inner_height())?,
    ))
}

/// Cascades a new window from the top left, below the bar, counting the
/// windows of every application on the page.
pub fn place(window: &Window) {
    let (Some(document), Some(canvas)) = (document(), window.canvas()) else {
        return;
    };
    let top = document
        .get_element_by_id(BAR)
        .map_or(0.0, |bar| bar.get_bounding_client_rect().bottom());
    let shown = canvases(&document).len().saturating_sub(1) % CASCADE;
    let step = CASCADE_STEP * shown as f64;
    window.set_outer_position(LogicalPosition::new(MARGIN + step, top + MARGIN + step));
    set_z(&canvas, top_z(&document) + 1);
}

/// Puts a window back where it was before the page reloaded, in the
/// stack too.
pub fn place_at(window: &Window, place: Place) {
    window.set_outer_position(LogicalPosition::new(place.x, place.y));
    match (place.z, window.canvas()) {
        (Some(z), Some(canvas)) => set_z(&canvas, z),
        _ => raise(window),
    }
}

/// How far up the stack of the page's windows a window is.
pub fn stacking(window: &Window) -> Option<i32> {
    let canvas = window.canvas()?;
    z(&canvas)
}

/// What was kept under `key` in local storage.
pub fn load_session(key: &str) -> Option<String> {
    local_storage()?.get_item(key).ok().flatten()
}

/// Keeps `text` under `key` in local storage; an empty text removes it.
pub fn save_session(key: &str, text: &str) {
    let Some(storage) = local_storage() else {
        return report("session: no local storage");
    };
    let stored = if text.is_empty() {
        storage.remove_item(key)
    } else {
        storage.set_item(key, text)
    };
    if stored.is_err() {
        report("session: browser storage full, the windows are not kept");
    }
}

/// Takes a closed window's canvas off the page; winit leaves it there.
pub fn remove(window: &Window) {
    if let Some(canvas) = window.canvas() {
        canvas.remove();
    }
}

/// Puts a window above all others on the page.
pub fn raise(window: &Window) {
    if let (Some(document), Some(canvas)) = (document(), window.canvas())
        && z(&canvas) != Some(top_z(&document))
    {
        set_z(&canvas, top_z(&document) + 1);
    }
}

/// Puts a window behind all others on the page.
pub fn lower(window: &Window) -> bool {
    let (Some(document), Some(canvas)) = (document(), window.canvas()) else {
        return false;
    };
    let bottom = canvases(&document).iter().filter_map(z).min().unwrap_or(0);
    set_z(&canvas, bottom - 1);
    true
}

/// A clipboard all applications on the page share, and other tabs of the
/// same site: it lives in the browser's local storage.
struct LocalClipboard;

impl Clipboard for LocalClipboard {
    fn get(&mut self) -> Option<String> {
        local_storage()?.get_item(CLIPBOARD).ok().flatten()
    }

    /// Also copies `text` out to the system clipboard; the browser may
    /// refuse that, when the page is not in front, say.
    fn set(&mut self, text: String) {
        if let Some(window) = web_sys::window() {
            let written = window.navigator().clipboard().write_text(&text);
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(e) = wasm_bindgen_futures::JsFuture::from(written).await {
                    report(&format!("clipboard: not copied out: {e:?}"));
                }
            });
        }
        keep_clipboard(&text);
    }
}

/// Whether the console should say more about `topic`: when the
/// local storage item `wimp:debug` names it, e.g. `share`.
pub fn debugging(topic: &str) -> bool {
    local_storage()
        .and_then(|s| s.get_item("wimp:debug").ok().flatten())
        .is_some_and(|topics| topics.split(',').any(|t| t.trim() == topic))
}

/// A line for the console.
pub fn debug(message: &str) {
    web_sys::console::log_1(&message.into());
}

/// Puts `text` in the clipboard of the site's applications.
fn keep_clipboard(text: &str) {
    let stored = local_storage().map(|s| s.set_item(CLIPBOARD, text));
    if !matches!(stored, Some(Ok(()))) {
        report("clipboard: no local storage");
    }
}

/// How long a Ctrl-V left to the browser waits for its `paste` event,
/// which a browser may not send (nothing pasteable, say), in ms: then
/// the window pastes the site's clipboard as it is.
const PASTE_WAIT: i32 = 100;

thread_local! {
    /// A Ctrl-V was left to the browser, with Shift held or not, and its
    /// `paste` event has not come yet.
    static AWAITED_PASTE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Ctrl-V on a window does not reach winit, which would cancel what the
/// browser does with it: the browser sends a `paste` event instead, with
/// the system clipboard's text. That text goes into the site's clipboard
/// and the focused window pastes it ([`Wake::Paste`]). Every application
/// on the page listens; the one whose window has the keyboard pastes.
fn listen_for_paste(proxy: EventLoopProxy<Wake>) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let waiting = proxy.clone();
    let on_key = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
        let on_canvas = e
            .target()
            .is_some_and(|t| t.has_type::<HtmlCanvasElement>());
        let ctrl_v = e.ctrl_key() && !e.alt_key() && e.key().eq_ignore_ascii_case("v");
        if !(on_canvas && ctrl_v) {
            return;
        }
        e.stop_propagation();
        AWAITED_PASTE.set(Some(e.shift_key()));
        let waiting = waiting.clone();
        let late = Closure::once_into_js(move || {
            if let Some(shift) = AWAITED_PASTE.take() {
                let _ = waiting.send_event(Wake::Paste(shift));
            }
        });
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                late.unchecked_ref(),
                PASTE_WAIT,
            );
        }
    });
    window.add_event_listener_with_callback_and_bool(
        "keydown",
        on_key.as_ref().unchecked_ref(),
        true,
    )?;
    on_key.forget();
    let page = document().ok_or("no document")?;
    listen(&page, "paste", move |e: ClipboardEvent| {
        let text = e
            .clipboard_data()
            .and_then(|data| data.get_data("text/plain").ok())
            .filter(|text| !text.is_empty());
        let on_canvas = document()
            .and_then(|d| d.active_element())
            .is_some_and(|focused| focused.has_type::<HtmlCanvasElement>());
        let (Some(text), true) = (text, on_canvas) else {
            return;
        };
        e.prevent_default();
        keep_clipboard(&text);
        let shift = AWAITED_PASTE.take().unwrap_or(false);
        let _ = proxy.send_event(Wake::Paste(shift));
    })
}

/// The page notes that a window of `app` has the keyboard, for the soft
/// keyboard to know whose it is.
pub fn note_focus(app: &str) {
    if let Some(body) = document().and_then(|d| d.body()) {
        let _ = body.set_attribute(FOCUS, app);
    }
}

/// Where the page notes whose window has the keyboard.
const FOCUS: &str = "data-wimp-focus";

/// On a touch screen, a button that brings up the soft keyboard: a
/// canvas cannot. It focuses a text field nobody sees, one for the page
/// whichever application makes it; what is typed there goes to the
/// window last focused, of the application that had it
/// ([`Wake::Typed`]). Only that application reads and resets the field.
fn listen_for_soft_keys(app: &str, proxy: EventLoopProxy<Wake>) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let coarse = window
        .match_media("(pointer: coarse)")?
        .is_some_and(|query| query.matches());
    if !coarse {
        return Ok(());
    }
    let page = document().ok_or("no document")?;
    let field = match page.get_element_by_id(SOFT_FIELD_ID) {
        Some(field) => field.dyn_into::<HtmlTextAreaElement>()?,
        None => add_soft_keyboard(&page)?,
    };
    let (app, typing) = (app.to_owned(), proxy.clone());
    let read = field.clone();
    let owner = app.clone();
    listen(&field, "input", move |_: Event| {
        if !has_focus_of(&owner) {
            return;
        }
        let typed = keys::soft_typed(&read.value());
        reset_soft_field(&read);
        if !typed.is_empty() {
            let _ = typing.send_event(Wake::Typed(typed));
        }
    })?;
    listen(&field, "keydown", move |e: KeyboardEvent| {
        let Some(key) = keys::soft_key(&e.key()).filter(|_| has_focus_of(&app)) else {
            return;
        };
        e.prevent_default();
        let stroke = Input::Key(Stroke {
            key,
            shift: e.shift_key(),
            ctrl: e.ctrl_key(),
        });
        let _ = proxy.send_event(Wake::Typed(vec![stroke]));
    })
}

const SOFT_FIELD_ID: &str = "wimp-keys";

/// The page's hidden text field and the button that focuses it.
fn add_soft_keyboard(page: &Document) -> Result<HtmlTextAreaElement, JsValue> {
    let body = page.body().ok_or("no body")?;
    let field = element::<HtmlTextAreaElement>(page, "textarea")?;
    field.set_id(SOFT_FIELD_ID);
    for (name, value) in [
        ("autocapitalize", "off"),
        ("autocomplete", "off"),
        ("autocorrect", "off"),
        ("spellcheck", "false"),
        ("aria-hidden", "true"),
        (
            "style",
            "position: fixed; left: 0; bottom: 0; width: 1px; height: 1px; opacity: 0; font-size: 16px;",
        ),
    ] {
        field.set_attribute(name, value)?;
    }
    reset_soft_field(&field);
    let button = element::<HtmlButtonElement>(page, "button")?;
    button.set_id("wimp-keyboard");
    button.set_text_content(Some("\u{2328}"));
    button.set_title("Keyboard");
    button.set_attribute(
        "style",
        "position: fixed; right: 12px; bottom: calc(12px + var(--wimp-bar, 0px)); z-index: 1000; font-size: 24px; padding: 6px 10px;",
    )?;
    let focused = field.clone();
    listen(&button, "click", move |_: Event| {
        reset_soft_field(&focused);
        let _ = focused.focus();
    })?;
    body.append_with_node_2(&field, &button)?;
    Ok(field)
}

fn reset_soft_field(field: &HtmlTextAreaElement) {
    field.set_value(keys::SOFT_FIELD);
    let end = keys::SOFT_FIELD.len() as u32;
    let _ = field.set_selection_range(end, end);
}

fn has_focus_of(app: &str) -> bool {
    document()
        .and_then(|d| d.body())
        .and_then(|body| body.get_attribute(FOCUS))
        .is_some_and(|owner| owner == app)
}

/// Whether `window` has the keyboard: its canvas is the page's focused
/// element.
pub fn has_focus(window: &Window) -> bool {
    let focused = document().and_then(|d| d.active_element());
    match (focused, window.canvas()) {
        (Some(focused), Some(canvas)) => focused == **canvas,
        _ => false,
    }
}

pub fn system_clipboard() -> Rc<RefCell<dyn Clipboard>> {
    Rc::new(RefCell::new(LocalClipboard))
}

fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn document() -> Option<Document> {
    web_sys::window()?.document()
}

/// The windows on the page, of every application.
fn canvases(document: &Document) -> Vec<HtmlElement> {
    let Ok(list) = document.query_selector_all("canvas") else {
        return Vec::new();
    };
    (0..list.length())
        .filter_map(|i| list.item(i))
        .filter_map(|node| node.dyn_into::<HtmlElement>().ok())
        .collect()
}

fn z(canvas: &HtmlElement) -> Option<i32> {
    canvas
        .style()
        .get_property_value("z-index")
        .ok()?
        .parse()
        .ok()
}

fn top_z(document: &Document) -> i32 {
    canvases(document).iter().filter_map(z).max().unwrap_or(0)
}

fn set_z(canvas: &HtmlElement, z: i32) {
    if let Err(e) = canvas.style().set_property("z-index", &z.to_string()) {
        web_sys::console::error_1(&e);
    }
}

/// The bar first on the page: upload field, status line and the forms
/// for mounts and programs.
/// Another application on the same page only adds its crash reports.
fn add_bar() -> Result<(), JsValue> {
    let document = document().ok_or("no document")?;
    if let Some(bar) = document.get_element_by_id(BAR) {
        let bar: HtmlElement = bar.dyn_into()?;
        for file in crate::crash::pending() {
            add_crash_report(&document, &bar, file)?;
        }
        return Ok(());
    }
    let bar = element::<HtmlElement>(&document, "div")?;
    bar.set_id(BAR);
    let status = element::<HtmlElement>(&document, "span")?;
    status.set_text_content(Some(&format!("Files go to {}", home().display())));
    add_uploads(&document, &bar, &status)?;
    bar.append_with_node_1(&status)?;
    add_mounts_form(&document, &bar, &status)?;
    programs::add_form(&document, &bar, &status)?;
    share::add_share(&document, &bar)?;
    for file in crate::crash::pending() {
        add_crash_report(&document, &bar, file)?;
    }
    document
        .body()
        .ok_or("no body")?
        .prepend_with_node_1(&bar)?;
    Ok(())
}

/// The upload field, and the page taking dropped files.
fn add_uploads(
    document: &Document,
    bar: &HtmlElement,
    status: &HtmlElement,
) -> Result<(), JsValue> {
    let input = element::<HtmlInputElement>(document, "input")?;
    input.set_type("file");
    input.set_multiple(true);
    bar.append_with_node_1(&input)?;
    let shown = status.clone();
    let chosen = input.clone();
    listen(&input, "change", move |_: Event| {
        import(chosen.files(), &home(), Some(&shown));
    })?;
    listen(document, "dragover", |e: DragEvent| e.prevent_default())?;
    let status = status.clone();
    listen(document, "drop", move |e: DragEvent| {
        e.prevent_default();
        import(
            e.data_transfer().and_then(|d| d.files()),
            &home(),
            Some(&status),
        );
    })
}

/// Lets the user choose files to store in `dir`; the views hear of them
/// once they are stored (see [`crate::app::View::files_arrived`]).
pub fn upload(dir: &Path) -> io::Result<()> {
    let document = document().ok_or_else(|| io::Error::other("no document"))?;
    let input = element::<HtmlInputElement>(&document, "input").map_err(js_error)?;
    input.set_type("file");
    input.set_multiple(true);
    let (chosen, dir) = (input.clone(), dir.to_owned());
    listen(&input, "change", move |_: Event| {
        import(chosen.files(), &dir, None)
    })
    .map_err(js_error)?;
    input.click();
    Ok(())
}

/// The mounts form, folded away: one mount's settings, filled in from
/// the table when its name is typed (all but the secret, which stays
/// unless a new one is typed), and the whole table imported from a file
/// or downloaded as one.
fn add_mounts_form(
    document: &Document,
    bar: &HtmlElement,
    status: &HtmlElement,
) -> Result<(), JsValue> {
    let form = element::<HtmlElement>(document, "details")?;
    form.set_id("wimp-mounts");
    let summary = element::<HtmlElement>(document, "summary")?;
    summary.set_text_content(Some("Mounts"));
    form.append_with_node_1(&summary)?;
    let mut fields = Vec::new();
    for (setting, placeholder) in MOUNT_FIELDS {
        let input = element::<HtmlInputElement>(document, "input")?;
        input.set_placeholder(placeholder);
        if setting == "secret_key" {
            input.set_type("password");
        }
        form.append_with_node_1(&input)?;
        fields.push((setting, input));
    }
    let fields: Fields = Rc::new(fields);
    let connect = button(document, "Connect")?;
    let forget = button(document, "Forget")?;
    let import = button(document, "Import\u{2026}")?;
    let export = button(document, "Export")?;
    let file = element::<HtmlInputElement>(document, "input")?;
    file.set_type("file");
    file.set_hidden(true);
    form.append_with_node_4(&connect, &forget, &import, &export)?;
    form.append_with_node_1(&file)?;
    bar.append_with_node_1(&form)?;
    match store::mounts() {
        Ok(mounts) => fill(&fields, mounts.0.first()),
        Err(problems) => status.set_text_content(Some(&table_problems(&problems))),
    }

    let (name, filled) = (fields[0].1.clone(), Rc::clone(&fields));
    listen(&name, "change", move |_: Event| {
        if let Ok(mounts) = store::mounts() {
            fill(&filled, mounts.get(&value(&filled, "name")));
        }
    })?;
    let (shown, typed) = (status.clone(), Rc::clone(&fields));
    listen(&connect, "click", move |_: Event| {
        shown.set_text_content(Some(&connected(&typed)));
    })?;
    let (shown, typed) = (status.clone(), Rc::clone(&fields));
    listen(&forget, "click", move |_: Event| {
        shown.set_text_content(Some(&forgotten(&value(&typed, "name"))));
    })?;
    let chooser = file.clone();
    listen(&import, "click", move |_: Event| chooser.click())?;
    let (shown, chosen) = (status.clone(), file.clone());
    listen(&file, "change", move |_: Event| {
        let Some(file) = chosen.files().and_then(|list| list.get(0)) else {
            return;
        };
        let (shown, fields) = (shown.clone(), Rc::clone(&fields));
        wasm_bindgen_futures::spawn_local(async move {
            let text = wasm_bindgen_futures::JsFuture::from(file.text()).await;
            let text = text.ok().and_then(|t| t.as_string());
            shown.set_text_content(Some(&imported(text.as_deref(), &fields)));
        });
    })?;
    let shown = status.clone();
    listen(&export, "click", move |_: Event| {
        let message = match store::download(store::MOUNTS_FILE) {
            Ok(()) => "Mount table downloaded: it holds the keys, keep it safe".to_owned(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => "No mount table yet".to_owned(),
            Err(e) => format!("Mount table: {e}"),
        };
        shown.set_text_content(Some(&message));
    })
}

/// Puts `mount`'s settings in the fields, the secret's place saying it
/// is kept; without a mount the fields keep what was typed.
fn fill(fields: &[(&str, HtmlInputElement)], mount: Option<&Mount>) {
    let Some(Mount { name, space, .. }) = mount else {
        return;
    };
    let mut space = space.clone();
    for (setting, input) in fields {
        match *setting {
            "name" => input.set_value(name),
            "secret_key" => {
                input.set_value("");
                input.set_placeholder("secret key (kept)");
            }
            _ => input.set_value(setting_of(&mut space, setting)),
        }
    }
}

fn value(fields: &[(&str, HtmlInputElement)], setting: &str) -> String {
    fields
        .iter()
        .find(|(s, _)| *s == setting)
        .map(|(_, input)| input.value().trim().to_owned())
        .unwrap_or_default()
}

/// Mounts what the fields say, replacing the mount of that name, and
/// says how that went. A table that would not read back is not kept.
fn connected(fields: &[(&str, HtmlInputElement)]) -> String {
    let name = value(fields, "name");
    if let Err(problem) = valid_name(&name) {
        return format!("Mount: {problem}");
    }
    let mut mounts = match store::mounts() {
        Ok(mounts) => mounts,
        Err(problems) => return table_problems(&problems),
    };
    let (mut space, share) = mounts
        .get(&name)
        .map(|m| (m.space.clone(), m.share))
        .unwrap_or_default();
    for (setting, _) in fields.iter().filter(|(s, _)| *s != "name") {
        let typed = value(fields, setting);
        if *setting != "secret_key" || !typed.is_empty() {
            *setting_of(&mut space, setting) = match *setting {
                "prefix" => typed.trim_matches('/').to_owned(),
                _ => typed,
            };
        }
    }
    mounts.set(Mount {
        name: name.clone(),
        space: space.clone(),
        share,
    });
    if let Err(problems) = Mounts::parse(&mounts.to_text()) {
        return table_problems(&problems);
    }
    let dir = Path::new("/").join(&name);
    let set = store::set_mounts(&mounts);
    if set.is_ok() {
        mounts_changed();
    }
    match set.and_then(|()| store::list(&dir)) {
        Ok(entries) => format!(
            "{} is {} on {}: {} entries",
            dir.display(),
            space.place(),
            space.endpoint,
            entries.len()
        ),
        Err(e) => format!("{}: {e}", dir.display()),
    }
}

/// Takes the mount `name` away and says so; its files stay.
fn forgotten(name: &str) -> String {
    let mut mounts = match store::mounts() {
        Ok(mounts) => mounts,
        Err(problems) => return table_problems(&problems),
    };
    if !mounts.remove(name) {
        return format!("No mount {name}");
    }
    match store::set_mounts(&mounts) {
        Ok(()) => {
            mounts_changed();
            format!("/{name} taken away; its files stay on the server")
        }
        Err(e) => format!("Mount table: {e}"),
    }
}

/// Makes the table in `text` the mount table, if it reads, and says
/// which mounts there are now.
fn imported(text: Option<&str>, fields: &[(&str, HtmlInputElement)]) -> String {
    let Some(text) = text else {
        return "Import: not a text file".to_owned();
    };
    let mounts = match Mounts::parse(text) {
        Ok(mounts) => mounts,
        Err(problems) => return table_problems(&problems),
    };
    if let Err(e) = store::set_mounts(&mounts) {
        return format!("Mount table: {e}");
    }
    mounts_changed();
    fill(fields, mounts.0.first());
    match mounts.names().collect::<Vec<_>>() {
        names if names.is_empty() => "No mounts".to_owned(),
        names => format!("Mounted: /{}", names.join(", /")),
    }
}

/// The windows on the top look again: a mount came or went.
fn mounts_changed() {
    share::wake(Wake::Arrived(PathBuf::from("/"), Vec::new()));
}

fn table_problems(problems: &[String]) -> String {
    format!("Mount table: {}", problems.join("; "))
}

/// A report of an earlier crash, open: the text, a field for a comment,
/// Send and Don't send. Either takes the report off the page.
fn add_crash_report(document: &Document, bar: &HtmlElement, file: PathBuf) -> Result<(), JsValue> {
    let panel = element::<HtmlElement>(document, "details")?;
    panel.set_class_name("wimp-crash");
    panel.set_attribute("open", "")?;
    let summary = element::<HtmlElement>(document, "summary")?;
    summary.set_text_content(Some(&format!(
        "{} stopped because of a bug. This report helps fixing it; nothing is sent unless you choose Send.",
        crate::crash::app()
    )));
    let text = element::<HtmlElement>(document, "pre")?;
    text.set_text_content(Some(&store::read_to_string(&file).unwrap_or_default()));
    let comment = element::<HtmlInputElement>(document, "input")?;
    comment.set_placeholder("What were you doing? (optional, sent with the report)");
    let send = button(document, "Send")?;
    let discard = button(document, "Don't send")?;
    let status = element::<HtmlElement>(document, "span")?;
    panel.append_with_node_3(&summary, &text, &comment)?;
    panel.append_with_node_3(&discard, &send, &status)?;
    bar.append_with_node_1(&panel)?;

    let (shown, sent, typed) = (panel.clone(), file.clone(), comment.clone());
    listen(&send, "click", move |_: Event| {
        match crate::crash::send(&sent, &typed.value()) {
            Ok(()) => shown.remove(),
            Err(e) => status.set_text_content(Some(&format!("Not sent: {e}"))),
        }
    })?;
    listen(&discard, "click", move |_: Event| {
        if let Err(e) = crate::crash::discard(&file) {
            report(&format!("{}: {e}", file.display()));
        }
        panel.remove();
    })
}

fn setting_of<'a>(space: &'a mut Shared, setting: &str) -> &'a mut String {
    match setting {
        "endpoint" => &mut space.endpoint,
        "bucket" => &mut space.bucket,
        "prefix" => &mut space.prefix,
        "region" => &mut space.region,
        "access_key" => &mut space.access_key,
        _ => &mut space.secret_key,
    }
}

fn button(document: &Document, label: &str) -> Result<HtmlButtonElement, JsValue> {
    let button = element::<HtmlButtonElement>(document, "button")?;
    button.set_type("button");
    button.set_text_content(Some(label));
    Ok(button)
}

fn element<T: JsCast>(document: &Document, tag: &str) -> Result<T, JsValue> {
    Ok(document.create_element(tag)?.unchecked_into())
}

/// Calls `handle` on every `event` of `target`, as long as the page lives.
fn listen<E: FromWasmAbi + 'static>(
    target: &web_sys::EventTarget,
    event: &str,
    handle: impl FnMut(E) + 'static,
) -> Result<(), JsValue> {
    let closure = Closure::<dyn FnMut(E)>::new(handle);
    target.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())?;
    closure.forget();
    Ok(())
}

/// Stores `files` in `dir`, saying how that went in `status` if there
/// is one, and tells the views when all are stored.
fn import(files: Option<FileList>, dir: &Path, status: Option<&HtmlElement>) {
    let Some(files) = files else { return };
    let files: Vec<File> = (0..files.length()).filter_map(|i| files.get(i)).collect();
    let left = Rc::new(std::cell::Cell::new(files.len()));
    let problems = Rc::new(RefCell::new(Vec::new()));
    let largest = store::largest_file(dir);
    for file in files {
        let path = dir.join(file.name());
        let (status, left, dir) = (status.cloned(), Rc::clone(&left), dir.to_owned());
        let problems = Rc::clone(&problems);
        let stored = move |outcome: Result<String, String>| {
            match (&status, outcome) {
                (Some(status), Ok(message) | Err(message)) => {
                    status.set_text_content(Some(&message));
                }
                (None, Err(message)) => problems.borrow_mut().push(message),
                (None, Ok(_)) => {}
            }
            left.set(left.get() - 1);
            if left.get() == 0 {
                arrived(dir, problems.take());
            }
        };
        let size = file.size() as u64;
        if let Err(message) = store::fits(&file.name(), size, largest) {
            stored(Err(message));
            continue;
        }
        if store::backend::is_shared(&path) && size > store::multipart::ONE_REQUEST {
            let modified = file.last_modified() as u64;
            let shown = path.clone();
            let progress = throttled(move |done, total| uploading(shown.clone(), done, total));
            store::backend::transfer::send(file.into(), modified, &path, progress, stored);
            continue;
        }
        if let Err(e) = read_into(file, path, stored) {
            report(&format!("{e:?}"));
        }
    }
}

/// Tells the event loop that the views have news.
pub fn wake() {
    WAKER.with_borrow(|waker| {
        if let Some(waker) = waker {
            let _ = waker.send_event(Wake::Views);
        }
    });
}

/// Tells the event loop how much of the file to `path` is uploaded.
fn uploading(path: PathBuf, done: u64, total: u64) {
    WAKER.with_borrow(|waker| {
        if let Some(waker) = waker {
            let _ = waker.send_event(Wake::Uploading(path, done, total));
        }
    });
}

/// `report`, called at most once a second, and always for the end.
fn throttled(report: impl Fn(u64, u64) + 'static) -> impl Fn(u64, u64) + 'static {
    let last = std::cell::Cell::new(0.0);
    move |done, total| {
        let now = js_sys::Date::now();
        if done >= total || now - last.get() >= 1000.0 {
            last.set(now);
            report(done, total);
        }
    }
}

/// Tells the event loop that files arrived in `dir`, and which did not.
fn arrived(dir: PathBuf, problems: Vec<String>) {
    WAKER.with_borrow(|waker| {
        if let Some(waker) = waker {
            let _ = waker.send_event(Wake::Arrived(dir, problems));
        }
    });
}

/// Reads `file`, stores it at `path` once it is read, and tells `done`
/// how that went.
fn read_into(
    file: File,
    path: PathBuf,
    done: impl FnOnce(Result<String, String>) + 'static,
) -> Result<(), JsValue> {
    let reader = FileReader::new()?;
    let read = reader.clone();
    let loaded = Closure::once_into_js(move |_: Event| {
        let bytes = read
            .result()
            .map(|buffer| js_sys::Uint8Array::new(&buffer).to_vec());
        let outcome = bytes
            .map_err(|e| format!("{e:?}"))
            .and_then(|b| store::write(&path, b).map_err(|e| e.to_string()))
            .map(|()| format!("Stored {}", path.display()))
            .map_err(|e| format!("{}: {e}", path.display()));
        done(outcome);
    });
    reader.set_onload(Some(loaded.unchecked_ref()));
    reader.read_as_array_buffer(&file)
}

fn home() -> std::path::PathBuf {
    store::home().unwrap_or_else(|| Path::new("/").into())
}
