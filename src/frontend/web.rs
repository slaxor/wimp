//! The frontend in the browser: windows are canvases appended to the
//! page, messages go to the console, the clipboard is private (reading
//! the browser's needs asynchronous permission prompts). Above the
//! windows an upload field and the page as drop target bring files into
//! the home directory of [`crate::store`], and a form sets up its shared
//! space.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::convert::FromWasmAbi;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    Document, DragEvent, Event, File, FileList, FileReader, HtmlButtonElement, HtmlElement,
    HtmlInputElement,
};
use winit::application::ApplicationHandler;
use winit::error::EventLoopError;
use winit::event_loop::EventLoop;
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys};
use winit::window::WindowAttributes;

use crate::clipboard::{Clipboard, Memory};
use crate::store::{self, Shared};

/// The fields of the shared space form: name and placeholder.
const SHARED_FIELDS: [(&str, &str); 5] = [
    ("endpoint", "https://objs.example.org"),
    ("bucket", "bucket"),
    ("region", "garage"),
    ("access_key", "access key id"),
    ("secret_key", "secret key"),
];

pub fn run<A: ApplicationHandler + 'static>(app: A) -> Result<Option<A>, EventLoopError> {
    if !crate::crash::installed() {
        std::panic::set_hook(Box::new(|info| report(&info.to_string())));
    }
    if let Err(e) = add_bar() {
        report(&format!("page: {e:?}"));
    }
    EventLoop::new()?.spawn_app(app);
    Ok(None)
}

pub fn report(message: &str) {
    web_sys::console::error_1(&message.into());
}

pub fn named(attrs: WindowAttributes, _app: &str) -> WindowAttributes {
    attrs.with_append(true)
}

pub fn system_clipboard() -> Rc<RefCell<dyn Clipboard>> {
    Rc::new(RefCell::new(Memory::default()))
}

/// The bar first on the page: upload field, status line and the shared
/// space form.
fn add_bar() -> Result<(), JsValue> {
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("no document")?;
    let bar = element::<HtmlElement>(&document, "div")?;
    bar.set_id("wimp-uploads");
    let status = element::<HtmlElement>(&document, "span")?;
    status.set_text_content(Some(&format!("Files go to {}", home().display())));
    add_uploads(&document, &bar, &status)?;
    bar.append_with_node_1(&status)?;
    add_shared_form(&document, &bar, &status)?;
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
        import(chosen.files(), &shown)
    })?;
    listen(document, "dragover", |e: DragEvent| e.prevent_default())?;
    let status = status.clone();
    listen(document, "drop", move |e: DragEvent| {
        e.prevent_default();
        import(e.data_transfer().and_then(|d| d.files()), &status);
    })
}

/// The shared space form, folded away: the fields filled in from the
/// settings in use except the secret, which stays unless a new one is
/// typed.
fn add_shared_form(
    document: &Document,
    bar: &HtmlElement,
    status: &HtmlElement,
) -> Result<(), JsValue> {
    let form = element::<HtmlElement>(document, "details")?;
    form.set_id("wimp-shared");
    let summary = element::<HtmlElement>(document, "summary")?;
    summary.set_text_content(Some("Shared space"));
    form.append_with_node_1(&summary)?;
    let mut known = Shared::load();
    let mut inputs = Vec::new();
    for (name, placeholder) in SHARED_FIELDS {
        let input = element::<HtmlInputElement>(document, "input")?;
        input.set_placeholder(placeholder);
        match (name, known.as_mut()) {
            ("secret_key", Some(_)) => input.set_placeholder("secret key (kept)"),
            (_, Some(shared)) => input.set_value(field(shared, name)),
            _ => {}
        }
        if name == "secret_key" {
            input.set_type("password");
        }
        form.append_with_node_1(&input)?;
        inputs.push((name, input));
    }
    let connect = button(document, "Connect")?;
    let forget = button(document, "Forget")?;
    form.append_with_node_2(&connect, &forget)?;
    bar.append_with_node_1(&form)?;

    let shown = status.clone();
    let typed = inputs.clone();
    listen(&connect, "click", move |_: Event| {
        shown.set_text_content(Some(&connected(&typed)));
    })?;
    let shown = status.clone();
    listen(&forget, "click", move |_: Event| {
        let message = match Shared::forget() {
            Ok(()) => "Shared space forgotten".to_owned(),
            Err(e) => format!("Shared space: {e}"),
        };
        shown.set_text_content(Some(&message));
    })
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

/// Sets up the shared space from the form and says how that went.
fn connected(inputs: &[(&str, HtmlInputElement)]) -> String {
    let mut shared = Shared::load().unwrap_or_default();
    for (name, input) in inputs {
        let value = input.value().trim().to_owned();
        if *name != "secret_key" || !value.is_empty() {
            *field(&mut shared, name) = value;
        }
    }
    let path = Path::new(Shared::MOUNT);
    match shared.save().and_then(|()| store::list(path)) {
        Ok(entries) => format!(
            "{} is {} on {}: {} entries",
            path.display(),
            shared.bucket,
            shared.endpoint,
            entries.len()
        ),
        Err(e) => format!("Shared space: {e}"),
    }
}

fn field<'a>(shared: &'a mut Shared, name: &str) -> &'a mut String {
    match name {
        "endpoint" => &mut shared.endpoint,
        "bucket" => &mut shared.bucket,
        "region" => &mut shared.region,
        "access_key" => &mut shared.access_key,
        _ => &mut shared.secret_key,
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

fn import(files: Option<FileList>, status: &HtmlElement) {
    let Some(files) = files else { return };
    for file in (0..files.length()).filter_map(|i| files.get(i)) {
        if let Err(e) = read_into_home(file, status.clone()) {
            status.set_text_content(Some(&format!("{e:?}")));
        }
    }
}

/// Reads `file` and stores it in the home directory once it is read.
fn read_into_home(file: File, status: HtmlElement) -> Result<(), JsValue> {
    let reader = FileReader::new()?;
    let done = reader.clone();
    let path = home().join(file.name());
    let loaded = Closure::once_into_js(move |_: Event| {
        let bytes = done
            .result()
            .map(|buffer| js_sys::Uint8Array::new(&buffer).to_vec());
        let message = match bytes
            .map_err(|e| format!("{e:?}"))
            .and_then(|b| store::write(&path, b).map_err(|e| e.to_string()))
        {
            Ok(()) => format!("Stored {}", path.display()),
            Err(e) => format!("{}: {e}", path.display()),
        };
        status.set_text_content(Some(&message));
    });
    reader.set_onload(Some(loaded.unchecked_ref()));
    reader.read_as_array_buffer(&file)
}

fn home() -> std::path::PathBuf {
    store::home().unwrap_or_else(|| Path::new("/").into())
}
