//! wimp: a RISC OS look-and-feel toolkit for small applications.
//!
//! Everything renders into a plain `0x00RRGGBB` pixel buffer through
//! [`canvas::Canvas`]; applications turn [`input::Input`] into drawing.
//! The `winit` feature adds the window and input plumbing in [`frontend`].
//! Files go through [`store`] and the clock through [`time`], which work
//! natively and in the browser (`wasm32`) alike.

pub mod app;
pub mod canvas;
pub mod clipboard;
pub mod command;
pub mod dialog;
pub mod field;
pub mod filepicker;
pub mod filetype;
pub mod font;
#[cfg(feature = "winit")]
pub mod frontend;
pub mod furniture;
pub mod input;
pub mod keymap;
pub mod menu;
pub mod menus;
pub mod palette;
pub mod popups;
pub mod store;

/// A clock that works in the browser too: `std::time` panics there.
pub mod time {
    pub use web_time::{Duration, Instant, SystemTime, UNIX_EPOCH};
}
