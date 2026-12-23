// SPDX-License-Identifier: GPL-3.0-only
//! The frontend's native side: the event loop runs until the last window
//! closes, the system clipboard through arboard, messages on stderr.

use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::OnceLock;
use std::{io, thread};

use winit::application::ApplicationHandler;
use winit::error::EventLoopError;
use winit::event_loop::{EventLoop, EventLoopProxy};
use winit::window::{Window, WindowAttributes};

use super::session::Place;
use super::{Role, Wake};
use crate::canvas::Rect;
use crate::clipboard::{Clipboard, Memory};

/// Whether the application runs on after its last window closed.
pub const RUNS_WITHOUT_WINDOWS: bool = false;

/// Reaches the event loop from any thread.
static WAKER: OnceLock<EventLoopProxy<Wake>> = OnceLock::new();

pub fn run<A: ApplicationHandler<Wake> + 'static>(
    _app_name: &str,
    mut app: A,
) -> Result<Option<A>, EventLoopError> {
    let event_loop = EventLoop::with_user_event().build()?;
    WAKER.get_or_init(|| event_loop.create_proxy());
    event_loop.run_app(&mut app)?;
    Ok(Some(app))
}

/// Tells the event loop that the views have news.
pub fn wake() {
    if let Some(waker) = WAKER.get() {
        let _ = waker.send_event(Wake::Views);
    }
}

pub fn report(message: &str) {
    eprintln!("{message}");
}

/// Natively nothing is uploaded: files are on this computer already.
pub fn upload(_dir: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "files are on this computer already",
    ))
}

/// Runs `app <path>` and leaves it running; a thread waits for it so
/// that it does not linger as a zombie.
pub fn open_with(app: &str, path: &Path) -> io::Result<()> {
    let mut child = Command::new(app)
        .arg(path)
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("{app}: {e}")))?;
    thread::spawn(move || child.wait());
    Ok(())
}

/// Whether windows are kept across restarts: natively they are not.
pub const KEEPS_SESSION: bool = false;

/// Where a new window goes: the window manager decides.
pub fn place(_window: &Window) {}

/// Where a kept window goes: the window manager decides that too.
pub fn place_at(_window: &Window, _place: Place) {}

/// The window manager keeps the stack.
pub fn stacking(_window: &Window) -> Option<i32> {
    None
}

/// Nothing is kept natively.
pub fn load_session(_key: &str) -> Option<String> {
    None
}

/// Nothing is kept natively.
pub fn save_session(_key: &str, _text: &str) {}

/// Natively windows are not shared.
pub fn role() -> Role {
    Role::Alone
}

/// Natively nobody shares.
pub fn owner() -> Option<crate::share::Owner> {
    None
}

/// Natively there is no session to tell about.
pub fn share_status(_app: &str, _standing: &str) {}

/// A connection to the relay, which natively there never is.
pub struct Link;

impl Link {
    pub fn send(&self, _data: &[u8]) {}
}

/// Natively there is no relay to connect to.
pub fn connect(
    _app: &str,
    _id: &str,
    _proof: Option<String>,
    _number: u64,
) -> Result<Link, String> {
    Err("sharing needs the browser".into())
}

/// Never called: natively nothing is sealed, as nothing is shared.
pub fn nonce() -> [u8; 12] {
    unreachable!("natively nothing is shared")
}

/// Whether the log should say more about `topic`: natively, when
/// `WIMP_DEBUG` names it.
pub fn debugging(topic: &str) -> bool {
    std::env::var("WIMP_DEBUG").is_ok_and(|topics| topics.split(',').any(|t| t == topic))
}

/// A line for the log, on stderr.
pub fn debug(message: &str) {
    eprintln!("{message}");
}

/// Natively the keyboard finds the focused window itself.
pub fn note_focus(_app: &str) {}

/// Natively nothing else hosts.
pub fn may_host(_app: &str, _id: &str) -> bool {
    true
}

/// Natively no mounts are lent: there is no session to lend them to.
pub fn lent_mounts() -> Vec<(String, crate::share::Mode)> {
    Vec::new()
}

/// Never called natively, as nothing is shared.
pub fn lend(dir: &str) -> crate::share::Grant {
    crate::share::Grant {
        dir: dir.to_owned(),
        problem: "sharing needs the browser".into(),
        ..crate::share::Grant::default()
    }
}

/// Natively nothing is borrowed.
pub fn borrow(_mounts: Vec<(String, crate::share::Mode)>) {}

/// Natively nothing is borrowed.
pub fn borrowed() -> Vec<(String, crate::share::Mode)> {
    Vec::new()
}

/// Never called natively, as nothing is shared.
pub fn granted(grant: crate::share::Grant) -> std::path::PathBuf {
    std::path::PathBuf::from(grant.dir)
}

/// Natively nothing is asked for.
pub fn take_asks() -> Vec<String> {
    Vec::new()
}

/// Takes a closed window off the screen: dropping it does.
pub fn remove(_window: &Window) {}

/// Puts a window on top: the window manager does, on focus.
pub fn raise(_window: &Window) {}

/// Whether `window` has the keyboard.
pub fn has_focus(window: &Window) -> bool {
    window.has_focus()
}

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

/// A menu's window: under X11 one the window manager leaves alone, so
/// it goes where it is put and takes no focus.
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
pub fn menu_attributes(attrs: WindowAttributes) -> WindowAttributes {
    use winit::platform::x11::{WindowAttributesExtX11, WindowType};
    attrs
        .with_override_redirect(true)
        .with_x11_window_type(vec![WindowType::PopupMenu])
}

#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
)))]
pub fn menu_attributes(attrs: WindowAttributes) -> WindowAttributes {
    attrs.with_window_level(winit::window::WindowLevel::AlwaysOnTop)
}

/// The screen `window` is on, in physical pixels.
pub fn screen(window: &Window) -> Option<Rect> {
    let monitor = window.current_monitor()?;
    let (at, size) = (monitor.position(), monitor.size());
    Some(Rect::new(
        at.x,
        at.y,
        i32::try_from(size.width).ok()?,
        i32::try_from(size.height).ok()?,
    ))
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
