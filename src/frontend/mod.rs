// SPDX-License-Identifier: GPL-3.0-only
//! Windows on screen, natively (Wayland, X11, Windows, macOS) and in the
//! browser: [`run`] opens one for each [`View`] and carries out their
//! [`crate::app::Action`]s. Around it: configuration files, the system
//! clipboard and a place for messages without a window.
//!
//! The windows have no decorations of the window manager's: views draw
//! RISC OS furniture themselves (see [`crate::furniture`]). The pixel
//! scale follows the display, rounded to a whole number, or
//! `WIMP_SCALE`. Under sway, the back icon and window cycling go through
//! sway's marks, since Wayland lets no program raise its own windows.

mod keys;
#[cfg_attr(not(target_arch = "wasm32"), path = "native.rs")]
#[cfg_attr(target_arch = "wasm32", path = "web.rs")]
mod platform;
mod resize;
mod session;
mod sharing;
#[cfg_attr(not(unix), path = "sway_none.rs")]
mod sway;
mod touch;
mod windows;

use std::cell::RefCell;
use std::error::Error;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::{env, io};

use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::app::View;
use crate::canvas::Canvas;
use crate::clipboard::Clipboard;
use crate::palette::BLACK;
use crate::store;
use resize::MIN_SIZE;
use session::Session;
use windows::{Restore, Windows};

/// What wakes the event loop besides the windows.
#[derive(Debug)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(dead_code, reason = "only the page wakes the event loop")
)]
enum Wake {
    /// A thread of the application's has news (see [`wake`]).
    Views,
    /// The desktop asks for a new window (see [`View::new_window`]).
    Launch,
    /// Another application asks to open a file (see [`View::open_file`]).
    Open(PathBuf),
    /// So many bytes of the file uploaded to this path, of so many (see
    /// [`View::uploading`]).
    Uploading(PathBuf, u64, u64),
    /// Uploaded files are stored in this directory (see
    /// [`View::files_arrived`]), but for those the messages are about.
    Arrived(PathBuf, Vec<String>),
    /// The page's Share controls: sharing started or stopped.
    Share(bool),
    /// News from the relay connection with this number.
    Net(u64, Net),
    /// The browser pasted into the page, Shift held or not: the clipboard
    /// holds what it brought, the focused window pastes it.
    #[cfg_attr(
        not(target_arch = "wasm32"),
        expect(dead_code, reason = "natively the clipboard is the system's")
    )]
    Paste(bool),
    /// The soft keyboard typed this, for the window last focused.
    Typed(Vec<crate::input::Input>),
    /// This tab may host its session now: the tab that did stopped.
    #[cfg_attr(
        not(target_arch = "wasm32"),
        expect(dead_code, reason = "natively one process hosts")
    )]
    MayHost,
}

/// What a connection to the relay reports.
#[derive(Debug)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(dead_code, reason = "only the browser connects to a relay")
)]
enum Net {
    Open,
    Data(Vec<u8>),
    Joined,
    Left,
    Closed,
}

/// This browser's part in a shared session.
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(dead_code, reason = "only a browser can be a guest")
)]
enum Role {
    /// Not shared: natively, or the owner has not pressed Share.
    Alone,
    /// Shows its windows to guests.
    Owner(crate::share::Owner),
    /// Shows the windows of another browser's.
    Guest(crate::share::Guest),
}

/// Opens a window of `size` logical pixels for each of `views` and runs
/// them until the last one closes. `app` names the program to the window
/// manager (the Wayland app_id, X11's `WM_CLASS`) and in messages.
///
/// Natively this returns when the program ends: with the error that
/// ended it early, if one did (a window that could not be created or
/// drawn). In the browser it returns at once and the page runs the
/// windows; such errors go to the console.
///
/// ```no_run
/// # use wimp::app::{Action, View};
/// # use wimp::canvas::Canvas;
/// # use wimp::input::Input;
/// # struct Hello;
/// # impl View for Hello {
/// #     fn handle(&mut self, _: Input) -> Action<Self> { Action::None }
/// #     fn draw(&self, _: &mut Canvas) {}
/// #     fn title(&self) -> String { String::new() }
/// #     fn report(&mut self, _: String) {}
/// # }
/// fn main() -> Result<(), Box<dyn std::error::Error>> {
///     wimp::frontend::run("hello", (640, 480), vec![Hello])
/// }
/// ```
pub fn run<V: View + 'static>(
    app: &str,
    size: (u32, u32),
    views: Vec<V>,
) -> Result<(), Box<dyn Error>> {
    let views = views.into_iter().map(|v| (v, None)).collect();
    start(app, Windows::new(app, size, views))
}

/// [`run`], with windows that come back after the page reloads and can
/// be shared. In the browser what each view's [`View::snapshot`] gives
/// is kept in local storage while the application runs, a second after a
/// change; on the next start `restore` turns each snapshot into a view
/// again, opened where its window was. `views` open only if no window
/// comes back.
///
/// The page's Share button shows the windows to guests through the
/// relay (see [`crate::share`]); on a guest's page, a session link,
/// `restore` makes the owner's windows and nothing is kept, and the
/// first of `views` opens no window of its own: it makes the guest's own
/// new windows, asked for there. Natively this is [`run`].
///
/// ```no_run
/// # use wimp::app::{Action, View};
/// # use wimp::canvas::Canvas;
/// # use wimp::input::Input;
/// struct Note(String);
/// impl View for Note {
///     fn snapshot(&self) -> Option<Vec<u8>> {
///         Some(self.0.clone().into_bytes())
///     }
/// #   fn handle(&mut self, _: Input) -> Action<Self> { Action::None }
/// #   fn draw(&self, _: &mut Canvas) {}
/// #   fn title(&self) -> String { String::new() }
/// #   fn report(&mut self, _: String) {}
/// }
///
/// fn main() -> Result<(), Box<dyn std::error::Error>> {
///     let fresh = vec![Note(String::new())];
///     wimp::frontend::run_restoring("note", (400, 300), fresh, |bytes| {
///         String::from_utf8(bytes.to_vec()).ok().map(Note)
///     })
/// }
/// ```
pub fn run_restoring<V: View + 'static>(
    app: &str,
    size: (u32, u32),
    views: Vec<V>,
    restore: impl FnMut(&[u8]) -> Option<V> + 'static,
) -> Result<(), Box<dyn Error>> {
    if !platform::KEEPS_SESSION {
        return run(app, size, views);
    }
    let mut restore: Restore<V> = Box::new(restore);
    let role = platform::role();
    if matches!(role, Role::Guest(_)) {
        let windows = Windows::new(app, size, Vec::new())
            .waiting_with(views.into_iter().next())
            .keeping(None, role, restore);
        return start(app, windows);
    }
    let (session, kept) = Session::load(app);
    let restored: Vec<_> = kept
        .into_iter()
        .filter_map(|k| Some((restore(&k.snapshot)?, Some(k.place))))
        .collect();
    let views = if restored.is_empty() {
        views.into_iter().map(|v| (v, None)).collect()
    } else {
        restored
    };
    let windows = Windows::new(app, size, views).keeping(Some(session), role, restore);
    start(app, windows)
}

fn start<V: View + 'static>(app: &str, windows: Windows<V>) -> Result<(), Box<dyn Error>> {
    match platform::run(app, windows)? {
        Some(windows) => windows.error.map_or(Ok(()), Err),
        None => Ok(()),
    }
}

/// Has every window's [`View::woken`] called soon, from the event loop.
/// For background threads: they leave their result where the view finds
/// it, a channel say, and call this. While no event loop runs, nothing
/// happens.
///
/// ```no_run
/// let (results, _receiver) = std::sync::mpsc::channel();
/// std::thread::spawn(move || {
///     let done = results.send("the answer");
///     wimp::frontend::wake();
///     done
/// });
/// ```
pub fn wake() {
    platform::wake();
}

/// Tells the user about a problem that has no window to show it: on
/// stderr, in the browser on the console.
pub fn report(message: &str) {
    platform::report(message);
}

/// Has `app` open the file at `path`, for a file manager: natively runs
/// `app <path>`, found on the `PATH`; on a desktop page the page starts
/// `app` if it does not run yet and hands it the path (see
/// [`View::open_file`]). Fails if `app` cannot be started, or with no
/// desktop page around this one.
pub fn open_with(app: &str, path: &Path) -> io::Result<()> {
    platform::open_with(app, path)
}

/// Lets the user choose files on their computer to store in `dir`, in
/// the browser; the views hear of them with [`View::files_arrived`].
/// Natively files already are where the user keeps them: unsupported.
pub fn upload(dir: &Path) -> io::Result<()> {
    platform::upload(dir)
}

/// The system clipboard, or a private one if there is none.
pub fn system_clipboard() -> Rc<RefCell<dyn Clipboard>> {
    platform::system_clipboard()
}

/// The pixel surface of a window.
type Surface = softbuffer::Surface<Rc<Window>, Rc<Window>>;

/// A window without decorations (the application draws RISC OS
/// furniture itself) and its surface, `size` in logical pixels. `app`
/// names the application to the window manager: the Wayland app_id and
/// the X11 `WM_CLASS`, e.g. for sway's `for_window [app_id="zap"]`. In
/// the browser the window is a canvas appended to the page.
fn create_window(
    event_loop: &ActiveEventLoop,
    app: &str,
    title: &str,
    size: (u32, u32),
) -> Result<(Rc<Window>, Surface), Box<dyn Error>> {
    let attrs = platform::named(Window::default_attributes(), app)
        .with_title(title)
        .with_decorations(false)
        .with_inner_size(LogicalSize::new(size.0, size.1))
        .with_min_inner_size(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1));
    let window = Rc::new(event_loop.create_window(attrs)?);
    let context = softbuffer::Context::new(Rc::clone(&window))?;
    let surface = Surface::new(&context, Rc::clone(&window))?;
    Ok((window, surface))
}

/// A window for a menu, `size` big at `at` on the screen, both in
/// physical pixels.
fn create_menu_window(
    event_loop: &ActiveEventLoop,
    at: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
) -> Result<(Rc<Window>, Surface), Box<dyn Error>> {
    let attrs = platform::menu_attributes(Window::default_attributes())
        .with_title("Menu")
        .with_decorations(false)
        .with_resizable(false)
        .with_inner_size(size)
        .with_position(at);
    let window = Rc::new(event_loop.create_window(attrs)?);
    window.set_outer_position(at);
    let context = softbuffer::Context::new(Rc::clone(&window))?;
    let surface = Surface::new(&context, Rc::clone(&window))?;
    Ok((window, surface))
}

/// Lets `draw` paint the whole window at `scale` and shows the result.
fn present(
    window: &Window,
    surface: &mut Surface,
    scale: u32,
    draw: impl FnOnce(&mut Canvas),
) -> Result<(), Box<dyn Error>> {
    let size = window.inner_size();
    let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
        return Ok(());
    };
    surface.resize(w, h)?;
    let mut buffer = surface.buffer_mut()?;
    buffer.fill(BLACK);
    draw(&mut Canvas::scaled(
        &mut buffer,
        size.width,
        size.height,
        scale,
    ));
    buffer.present()?;
    Ok(())
}

/// Pixel scale: `WIMP_SCALE` or the display's factor rounded.
fn integer_scale(factor: f64) -> u32 {
    env::var("WIMP_SCALE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| factor.round().max(1.0) as u32)
}

/// Where `app` keeps its configuration: `~/.config/<app>`
/// (`$XDG_CONFIG_HOME/<app>`), on Windows `%APPDATA%\<app>`, in the
/// browser `/home/.config/<app>` in [`crate::store`].
pub fn config_dir(app: &str) -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".config")))
        .or_else(|| env::var_os("APPDATA").map(PathBuf::from))
        .or_else(|| store::home().map(|home| home.join(".config")))?;
    Some(base.join(app))
}

/// The configuration file `name` of `app` (see [`config_dir`]), or
/// `default` if there is none. Applications bundle their default keys
/// and menus and let the user's own files replace them.
///
/// ```no_run
/// let keys = wimp::frontend::read_config("hello", "keys", "F3 SAVE\n")?;
/// let keymap = wimp::keymap::Keymap::parse(&keys)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn read_config(app: &str, name: &str, default: &str) -> io::Result<String> {
    let Some(path) = config_dir(app).map(|d| d.join(name)) else {
        return Ok(default.into());
    };
    match store::read_to_string(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(default.into()),
        Err(e) => Err(io::Error::new(e.kind(), format!("{}: {e}", path.display()))),
        ok => ok,
    }
}

/// The window that comes to the front when window `i` goes to the back:
/// the most recently focused other one. `stamps` are focus times.
fn window_below(stamps: &[u64], i: usize) -> Option<usize> {
    (0..stamps.len())
        .filter(|&j| j != i)
        .max_by_key(|&j| stamps[j])
}

#[cfg(test)]
mod tests {
    use super::window_below;

    #[test]
    fn back_brings_up_the_last_focused_window() {
        let cases: [(&[u64], usize, Option<usize>); 5] = [
            (&[0], 0, None),
            (&[0, 3], 0, Some(1)),
            (&[5, 2, 4], 0, Some(2)),
            (&[5, 2, 4], 2, Some(0)),
            (&[0, 0, 0], 1, Some(2)),
        ];
        for (stamps, i, want) in cases {
            assert_eq!(window_below(stamps, i), want, "{stamps:?} back {i}");
        }
    }
}
