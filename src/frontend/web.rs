//! The frontend in the browser: windows are canvases appended to the
//! page, messages go to the console, the clipboard is private (reading
//! the browser's needs asynchronous permission prompts). Above the
//! windows an upload field and the page as drop target bring files into
//! the home directory of [`crate::store`].

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::convert::FromWasmAbi;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    Document, DragEvent, Event, File, FileList, FileReader, HtmlElement, HtmlInputElement,
};
use winit::application::ApplicationHandler;
use winit::error::EventLoopError;
use winit::event_loop::EventLoop;
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys};
use winit::window::WindowAttributes;

use crate::clipboard::{Clipboard, Memory};
use crate::store;

pub fn run<A: ApplicationHandler + 'static>(app: A) -> Result<Option<A>, EventLoopError> {
    std::panic::set_hook(Box::new(|info| report(&info.to_string())));
    if let Err(e) = add_uploads() {
        report(&format!("uploads: {e:?}"));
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

/// The upload field with its status line, first on the page, and the
/// page taking dropped files.
fn add_uploads() -> Result<(), JsValue> {
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("no document")?;
    let body = document.body().ok_or("no body")?;
    let bar = element::<HtmlElement>(&document, "div")?;
    bar.set_id("wimp-uploads");
    let input = element::<HtmlInputElement>(&document, "input")?;
    input.set_type("file");
    input.set_multiple(true);
    let status = element::<HtmlElement>(&document, "span")?;
    status.set_text_content(Some(&format!("Files go to {}", home().display())));
    bar.append_with_node_2(&input, &status)?;
    body.prepend_with_node_1(&bar)?;

    let shown = status.clone();
    let chosen = input.clone();
    listen(&input, "change", move |_: Event| {
        import(chosen.files(), &shown)
    })?;
    listen(&document, "dragover", |e: DragEvent| e.prevent_default())?;
    listen(&document, "drop", move |e: DragEvent| {
        e.prevent_default();
        import(e.data_transfer().and_then(|d| d.files()), &status);
    })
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
