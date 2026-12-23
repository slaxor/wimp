// SPDX-License-Identifier: GPL-3.0-only
//! wimp: a desktop toolkit with a retro look for small applications.
//!
//! Applications draw everything themselves, in software, into a plain
//! `0x00RRGGBB` pixel buffer: window furniture, menus, dialogue boxes and
//! their own content. wimp provides those pieces and, with the `winit`
//! feature, the windows to show them in, natively and in the browser.
//! For a whole program using all of it, see `examples/demo.rs`:
//!
//! ```sh
//! cargo run --example demo --features winit
//! ```
//!
//! # The pieces
//!
//! | Module | What it is |
//! |---|---|
//! | [`canvas`], [`palette`], [`font`] | Drawing: rectangles, bevels, the Wimp colours, bitmap text |
//! | [`furniture`] | Back, close and toggle icons, title bar, scroll bars, resize icon; which part a click hit |
//! | [`app`], [`frontend`] | A [`View`](app::View) per window and the event loop that runs them |
//! | [`input`], [`keymap`], [`command`] | Mouse and keys; key bindings to command strings like `SAVE` or `GOTO 12` |
//! | [`menus`], [`popups`], [`menu`] | Menus defined in a file, opened and cascaded with the Menu button |
//! | [`dialog`], [`button`], [`field`], [`filepicker`] | A box with buttons, buttons alone, a text field with a caret, Open and Save |
//! | [`crash`] | A window offering to send a report when the program panics |
//! | [`mod@about`] | The application's name, running version, authors and license, for an Info box and crash reports |
//! | [`program`] | Programs on the user's computer, run in the background |
//! | [`store`], [`filetype`], [`clipboard`], [`time`] | Files (local storage in the browser), `,xxx` filetypes, clipboard, clock |
//!
//! # An application
//!
//! A window is a [`View`](app::View): it handles [`Input`](input::Input)
//! and draws itself. Whatever else should happen, it answers with an
//! [`Action`](app::Action): draw again, close, move the window, open
//! another one. [`frontend::run`] opens a window per view and carries
//! that out; [`frontend::run_restoring`] also brings the windows back
//! after the page reloads, in the browser. Coordinates are logical pixels; on a display with twice the
//! density the canvas has scale 2 and fonts use their larger face.
//!
//! The usual window: a [`furniture::Layout`] for the window's size, the
//! work area drawn first, the furniture around it, then whatever is open
//! on top: a file picker, a dialogue box, the menus.
//!
//! ```
//! use wimp::app::{Action, View};
//! use wimp::canvas::Canvas;
//! use wimp::font::Font;
//! use wimp::furniture::{self, Extent, Furniture, Layout, Part};
//! use wimp::input::{Button, Input};
//! use wimp::palette::{BLACK, WHITE};
//!
//! struct Note {
//!     layout: Layout,
//!     font: Font,
//!     text: String,
//! }
//!
//! impl View for Note {
//!     fn handle(&mut self, input: Input) -> Action<Self> {
//!         match input {
//!             Input::Resize { w, h } => {
//!                 self.layout = Layout { w, h };
//!                 Action::Redraw
//!             }
//!             Input::Char(c) => {
//!                 self.text.push(c);
//!                 Action::Redraw
//!             }
//!             Input::Press { x, y, button: Button::Select } => match self.layout.hit(x, y) {
//!                 Some(Part::Close) => Action::Close,
//!                 Some(Part::Title) => Action::Move,
//!                 Some(Part::Resize) => Action::ResizeDrag,
//!                 _ => Action::None,
//!             },
//!             Input::CloseRequest => Action::Close,
//!             _ => Action::None,
//!         }
//!     }
//!
//!     fn draw(&self, canvas: &mut Canvas) {
//!         let work = self.layout.work_inner();
//!         canvas.fill(work, WHITE);
//!         self.font.draw_str(canvas, work.x + 4, work.y + 4, &self.text, BLACK);
//!         let title = self.title();
//!         let whole = Extent { total: 1, visible: 1, offset: 0 };
//!         let window = Furniture { title: &title, focused: true, vertical: whole, horizontal: whole };
//!         furniture::draw(canvas, &self.layout, &self.font, &window);
//!     }
//!
//!     fn title(&self) -> String {
//!         "Note".into()
//!     }
//!
//!     fn report(&mut self, message: String) {
//!         self.text = message;
//!     }
//! }
//!
//! // What the front end does with a window, here without one:
//! let mut note = Note { layout: Layout { w: 0, h: 0 }, font: Font::spleen(), text: String::new() };
//! note.handle(Input::Resize { w: 200, h: 100 });
//! note.handle(Input::Char('!'));
//! let mut pixels = vec![0; 200 * 100];
//! note.draw(&mut Canvas::new(&mut pixels, 200, 100));
//! assert_eq!(note.handle(Input::Press { x: 30, y: 5, button: Button::Select }), Action::Close);
//! ```
//!
//! With the `winit` feature, `main` is then
//! `wimp::frontend::run("note", (400, 300), vec![note])`.
//!
//! # Keys and menus
//!
//! Commands are strings such as `SAVE` or `DELETE "PREV":GOTO 12`
//! ([`command`]). A keys file binds keys to them ([`keymap`]), a menus
//! file arranges them in menus ([`menus`]); an application bundles both
//! and lets the user replace them ([`frontend::read_config`]). The
//! application runs the commands and tells the menus, through
//! [`popups::MenuHost`], which entries are ticked or shaded, the key for
//! each, help for each, and the menus it builds at run time.
//!
//! # In the browser
//!
//! Built for `wasm32-unknown-unknown`, each window is a canvas on the
//! page, moved and stacked by its furniture, and [`store`] keeps files in
//! the browser's local storage, with uploads, downloads and buckets on S3
//! servers mounted as top-level directories. The application code stays the same;
//! `scripts/web.sh` builds the page. Several applications can share one
//! page, wimp's `desktop/`, started from its icon bar; it asks a running
//! one for more windows with [`View::new_window`](app::View::new_window).
//! A [`program`] runs on the user's computer from there too, once
//! `wimp-agent` runs on it.
//!
//! # Features
//!
//! - `winit`: [`frontend`], the windows and the event loop (winit and
//!   softbuffer), and [`crash`] reports (sent over HTTPS with ureq and
//!   rustls). Without it wimp only draws into buffers, which is all that
//!   tests need.

#![warn(missing_docs)]

pub mod about;
pub mod app;
pub mod button;
pub mod canvas;
pub mod clipboard;
pub mod command;
#[cfg(feature = "winit")]
pub mod crash;
pub mod dialog;
pub mod field;
pub mod filepicker;
pub mod filetype;
pub mod font;
#[cfg(feature = "winit")]
pub mod frontend;
pub mod furniture;
pub mod icons;
pub mod input;
pub mod keymap;
pub mod menu;
pub mod menus;
pub mod palette;
pub mod popups;
pub mod program;
#[cfg(target_arch = "wasm32")]
mod random;
pub mod share;
pub mod snapshot;
pub mod store;
mod wire;

/// A clock that works in the browser too: `std::time` panics there.
pub mod time {
    pub use web_time::{Duration, Instant, SystemTime, UNIX_EPOCH};
}
