//! The frontend's native side: the event loop runs until the last window
//! closes, the system clipboard through arboard, messages on stderr.

use std::cell::RefCell;
use std::rc::Rc;

use winit::application::ApplicationHandler;
use winit::error::EventLoopError;
use winit::event_loop::EventLoop;
use winit::window::{Window, WindowAttributes};

use super::Launch;
use crate::clipboard::{Clipboard, Memory};

/// Whether the application runs on after its last window closed.
pub const RUNS_WITHOUT_WINDOWS: bool = false;

pub fn run<A: ApplicationHandler<Launch> + 'static>(
    _app_name: &str,
    mut app: A,
) -> Result<Option<A>, EventLoopError> {
    EventLoop::with_user_event().build()?.run_app(&mut app)?;
    Ok(Some(app))
}

pub fn report(message: &str) {
    eprintln!("{message}");
}

/// Where a new window goes: the window manager decides.
pub fn place(_window: &Window) {}

/// Takes a closed window off the screen: dropping it does.
pub fn remove(_window: &Window) {}

/// Puts a window on top: the window manager does, on focus.
pub fn raise(_window: &Window) {}

/// Puts a window behind the others; `false`, as only the window manager
/// can, by focusing another one.
pub fn lower(_window: &Window) -> bool {
    false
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
