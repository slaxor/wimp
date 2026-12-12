//! winit and softbuffer plumbing shared by the applications: windows,
//! presenting a [`Canvas`], input translation, sway focus, resize drags,
//! configuration files and the system clipboard.

mod keys;
mod resize;
#[cfg_attr(not(unix), path = "sway_none.rs")]
mod sway;

use std::cell::RefCell;
use std::error::Error;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::{env, fs, io};

use winit::dpi::LogicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes};

use crate::canvas::Canvas;
use crate::clipboard::{Clipboard, Memory};
use crate::palette::BLACK;

pub use keys::{Click, map_button, map_key, wheel_lines};
pub use resize::{MIN_SIZE, ResizeDrag};
pub use sway::Sway;

/// The pixel surface of a window.
pub type Surface = softbuffer::Surface<Rc<Window>, Rc<Window>>;

/// A window without decorations (the application draws RISC OS
/// furniture itself) and its surface, `size` in logical pixels. `app`
/// names the application to the window manager: the Wayland app_id and
/// the X11 `WM_CLASS`, e.g. for sway's `for_window [app_id="zap"]`.
pub fn create_window(
    event_loop: &ActiveEventLoop,
    app: &str,
    title: &str,
    size: (u32, u32),
) -> Result<(Rc<Window>, Surface), Box<dyn Error>> {
    let attrs = named(Window::default_attributes(), app)
        .with_title(title)
        .with_decorations(false)
        .with_inner_size(LogicalSize::new(size.0, size.1))
        .with_min_inner_size(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1));
    let window = Rc::new(event_loop.create_window(attrs)?);
    let context = softbuffer::Context::new(Rc::clone(&window))?;
    let surface = Surface::new(&context, Rc::clone(&window))?;
    Ok((window, surface))
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
fn named(attrs: WindowAttributes, app: &str) -> WindowAttributes {
    use winit::platform::wayland::WindowAttributesExtWayland;
    attrs.with_name(app, app)
}

#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
)))]
fn named(attrs: WindowAttributes, _app: &str) -> WindowAttributes {
    attrs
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
/// `%APPDATA%\<app>`).
pub fn config_dir(app: &str) -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".config")))
        .or_else(|| env::var_os("APPDATA").map(PathBuf::from))?;
    Some(base.join(app))
}

/// The configuration file `name` of `app`, or `default` if there is none.
pub fn read_config(app: &str, name: &str, default: &str) -> io::Result<String> {
    let Some(path) = config_dir(app).map(|d| d.join(name)) else {
        return Ok(default.into());
    };
    match fs::read_to_string(&path) {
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

struct SystemClipboard(arboard::Clipboard);

impl Clipboard for SystemClipboard {
    fn get(&mut self) -> Option<String> {
        self.0.get_text().ok()
    }

    fn set(&mut self, text: String) {
        if let Err(e) = self.0.set_text(text) {
            eprintln!("clipboard: {e}");
        }
    }
}

/// The system clipboard, or a private one if there is none.
pub fn system_clipboard() -> Rc<RefCell<dyn Clipboard>> {
    match arboard::Clipboard::new() {
        Ok(clipboard) => Rc::new(RefCell::new(SystemClipboard(clipboard))),
        Err(e) => {
            eprintln!("no system clipboard ({e}), using a private one");
            Rc::new(RefCell::new(Memory::default()))
        }
    }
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
