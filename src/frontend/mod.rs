//! winit and softbuffer plumbing shared by the applications: the event
//! loop, windows, presenting a [`Canvas`], input translation, sway focus,
//! resize drags, configuration files and the clipboard. Natively and in
//! the browser alike; what differs lives in `native.rs` and `web.rs`.

mod keys;
#[cfg_attr(not(target_arch = "wasm32"), path = "native.rs")]
#[cfg_attr(target_arch = "wasm32", path = "web.rs")]
mod platform;
mod resize;
#[cfg_attr(not(unix), path = "sway_none.rs")]
mod sway;

use std::cell::RefCell;
use std::error::Error;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::{env, io};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::error::EventLoopError;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::canvas::Canvas;
use crate::clipboard::Clipboard;
use crate::palette::BLACK;
use crate::store;

pub use keys::{Click, map_button, map_key, wheel_lines};
pub use resize::{MIN_SIZE, ResizeDrag};
pub use sway::Sway;

/// Runs `app` until its last window closes and gives it back. In the
/// browser the page keeps running it after this returns, without it.
pub fn run<A: ApplicationHandler + 'static>(app: A) -> Result<Option<A>, EventLoopError> {
    platform::run(app)
}

/// Tells the user about a problem that has no window to show it: on
/// stderr, in the browser on the console.
pub fn report(message: &str) {
    platform::report(message);
}

/// The system clipboard, or a private one if there is none.
pub fn system_clipboard() -> Rc<RefCell<dyn Clipboard>> {
    platform::system_clipboard()
}

/// The pixel surface of a window.
pub type Surface = softbuffer::Surface<Rc<Window>, Rc<Window>>;

/// A window without decorations (the application draws RISC OS
/// furniture itself) and its surface, `size` in logical pixels. `app`
/// names the application to the window manager: the Wayland app_id and
/// the X11 `WM_CLASS`, e.g. for sway's `for_window [app_id="zap"]`. In
/// the browser the window is a canvas appended to the page.
pub fn create_window(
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

/// Lets `draw` paint the whole window at `scale` and shows the result.
pub fn present(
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
pub fn integer_scale(factor: f64) -> u32 {
    env::var("WIMP_SCALE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| factor.round().max(1.0) as u32)
}

/// `~/.config/<app>` (`$XDG_CONFIG_HOME/<app>`, on Windows
/// `%APPDATA%\<app>`, in the browser in its home directory).
pub fn config_dir(app: &str) -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".config")))
        .or_else(|| env::var_os("APPDATA").map(PathBuf::from))
        .or_else(|| store::home().map(|home| home.join(".config")))?;
    Some(base.join(app))
}

/// The configuration file `name` of `app`, or `default` if there is none.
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
pub fn window_below(stamps: &[u64], i: usize) -> Option<usize> {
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
