//! The frontend's native side: the event loop runs until the last window
//! closes, the system clipboard through arboard, messages on stderr.

use std::cell::RefCell;
use std::rc::Rc;

use winit::application::ApplicationHandler;
use winit::error::EventLoopError;
use winit::event_loop::EventLoop;
use winit::window::WindowAttributes;

use crate::clipboard::{Clipboard, Memory};

pub fn run<A: ApplicationHandler + 'static>(mut app: A) -> Result<Option<A>, EventLoopError> {
    EventLoop::new()?.run_app(&mut app)?;
    Ok(Some(app))
}

pub fn report(message: &str) {
    eprintln!("{message}");
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
pub fn named(attrs: WindowAttributes, app: &str) -> WindowAttributes {
    use winit::platform::wayland::WindowAttributesExtWayland;
    attrs.with_name(app, app)
}

#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
)))]
pub fn named(attrs: WindowAttributes, _app: &str) -> WindowAttributes {
    attrs
}

struct SystemClipboard(arboard::Clipboard);

impl Clipboard for SystemClipboard {
    fn get(&mut self) -> Option<String> {
        self.0.get_text().ok()
    }

    fn set(&mut self, text: String) {
        if let Err(e) = self.0.set_text(text) {
            report(&format!("clipboard: {e}"));
        }
    }
}

pub fn system_clipboard() -> Rc<RefCell<dyn Clipboard>> {
    match arboard::Clipboard::new() {
        Ok(clipboard) => Rc::new(RefCell::new(SystemClipboard(clipboard))),
        Err(e) => {
            report(&format!("no system clipboard ({e}), using a private one"));
            Rc::new(RefCell::new(Memory::default()))
        }
    }
}
