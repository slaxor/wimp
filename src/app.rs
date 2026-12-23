// SPDX-License-Identifier: GPL-3.0-only
//! The application side of windows. A [`View`] is what one window shows
//! and how it answers input; the [`Action`] it returns tells the windows'
//! owner what else to do: draw again, close, open another window.
//! With the `winit` feature, [`crate::frontend::run`] is that owner.
//!
//! ```
//! use wimp::app::{Action, View};
//! use wimp::canvas::Canvas;
//! use wimp::input::Input;
//! use wimp::palette::WHITE;
//!
//! struct Hello;
//!
//! impl View for Hello {
//!     fn handle(&mut self, input: Input) -> Action<Self> {
//!         match input {
//!             Input::CloseRequest => Action::Close,
//!             Input::Resize { .. } => Action::Redraw,
//!             _ => Action::None,
//!         }
//!     }
//!
//!     fn draw(&self, canvas: &mut Canvas) {
//!         canvas.fill(canvas.bounds(), WHITE);
//!     }
//!
//!     fn title(&self) -> String {
//!         "Hello".into()
//!     }
//!
//!     fn report(&mut self, _message: String) {}
//! }
//!
//! assert_eq!(Hello.handle(Input::CloseRequest), Action::Close);
//! ```

use std::fmt;
use std::path::Path;

use crate::canvas::Canvas;
use crate::command::Call;
use crate::input::Input;
use crate::popups::MenuContext;

/// What happens after a view handled an input.
pub enum Action<V> {
    /// Nothing to show.
    None,
    /// This window needs drawing again.
    Redraw,
    /// Every window needs drawing again: something they share changed.
    RedrawAll,
    /// Close this window. The program ends with its last window.
    Close,
    /// Fill the screen with this window, or give it back its size.
    ToggleSize,
    /// Move the window with the pointer, as when dragging the title bar.
    Move,
    /// Resize the window with the pointer, as when dragging the resize icon.
    ResizeDrag,
    /// Send this window behind the others (the back icon).
    Back,
    /// Bring the next window to the front.
    NextWindow,
    /// Open another window showing this view.
    Open(Box<V>),
    /// Show this view in this window instead: e.g. a file opened from a
    /// window that is still new and empty, which would only be in the way.
    Replace(Box<V>),
    /// Open the menu of this name from [`View::menus`] at the pointer.
    /// The frontend runs it: free of the window, where the platform can
    /// place windows, else over it.
    Menu(String),
}

impl<V> Action<V> {
    /// The more significant of two actions: anything the windows must do
    /// beats a redraw, which beats nothing. Handy when one input does
    /// several things.
    ///
    /// ```
    /// use wimp::app::Action;
    ///
    /// let cases: [(Action<()>, Action<()>, Action<()>); 3] = [
    ///     (Action::None, Action::Redraw, Action::Redraw),
    ///     (Action::Redraw, Action::Close, Action::Close),
    ///     (Action::Close, Action::Redraw, Action::Close),
    /// ];
    /// for (first, then, both) in cases {
    ///     assert_eq!(first.and(then), both);
    /// }
    /// ```
    pub fn and(self, next: Action<V>) -> Action<V> {
        match (self, next) {
            (a, Action::None) => a,
            (Action::None | Action::Redraw, b) => b,
            (a, _) => a,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Action::None => "None",
            Action::Redraw => "Redraw",
            Action::RedrawAll => "RedrawAll",
            Action::Close => "Close",
            Action::ToggleSize => "ToggleSize",
            Action::Move => "Move",
            Action::ResizeDrag => "ResizeDrag",
            Action::Back => "Back",
            Action::NextWindow => "NextWindow",
            Action::Open(_) => "Open",
            Action::Replace(_) => "Replace",
            Action::Menu(_) => "Menu",
        }
    }
}

/// Actions are equal when they ask for the same thing; two `Open`s (or
/// `Replace`s) are equal whatever views they carry, which tests compare
/// themselves.
impl<V> PartialEq for Action<V> {
    fn eq(&self, other: &Self) -> bool {
        self.name() == other.name()
    }
}

impl<V> Eq for Action<V> {}

/// The variant's name, `Open(..)` for an `Open`, `Replace(..)` for a
/// `Replace`.
impl<V> fmt::Debug for Action<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Action::Open(_) => write!(f, "Open(..)"),
            Action::Replace(_) => write!(f, "Replace(..)"),
            Action::Menu(root) => write!(f, "Menu({root:?})"),
            other => write!(f, "{}", other.name()),
        }
    }
}

/// What one window shows and how it answers input.
pub trait View: Sized {
    /// Answers `input`. A window gets an [`Input::Resize`] with its size
    /// before it is drawn for the first time.
    fn handle(&mut self, input: Input) -> Action<Self>;

    /// Paints the whole window.
    fn draw(&self, canvas: &mut Canvas);

    /// The window's title, asked after every redraw.
    fn title(&self) -> String;

    /// Shows `message`, a problem met carrying out one of this view's
    /// actions, e.g. that there is no other window to bring forward.
    fn report(&mut self, message: String);

    /// The modifier keys changed. Nothing happens unless the view wants
    /// to know, e.g. to constrain a drag while Shift is held.
    fn modifiers(&mut self, _shift: bool, _ctrl: bool) -> Action<Self> {
        Action::None
    }

    /// A thread of the application's has news (see `frontend::wake`).
    /// Every view is asked; each looks whether the news are for it.
    fn woken(&mut self) -> Action<Self> {
        Action::None
    }

    /// A new, empty window of the same application, for a launcher: the
    /// desktop's icon bar asks for one when the application already
    /// runs. None unless the view makes one.
    fn new_window(&mut self) -> Option<Self> {
        None
    }

    /// Opens the file at `path` for another application, a file
    /// manager's double click: [`Action::Open`] with a window on it, or
    /// [`Action::Replace`] if this window is new and empty. With
    /// [`crate::frontend::open_with`] it reaches the window used last,
    /// or the last one closed. None, the default, opens nothing; the
    /// application then says that it opens no files this way.
    fn open_file(&mut self, _path: &Path) -> Action<Self> {
        Action::None
    }

    /// Something dragged out of `from`, another window of this
    /// application, was let go at `x`, `y` in this one: a file manager's
    /// files dropped into another directory. `from` learns of the end of
    /// its drag after this, with [`Input::Release`]. Nothing happens
    /// unless the view takes drops.
    fn drop_from(&mut self, _from: &mut Self, _x: i32, _y: i32) -> Action<Self> {
        Action::None
    }

    /// Files arrived in `dir`, in the browser: uploaded from the page's
    /// upload field or a drop on the page (into the home directory), or
    /// [`crate::frontend::upload`], or lent by the host of a shared
    /// session. Nothing happens unless the view shows directories; a
    /// view with an open [`FilePicker`](crate::filepicker::FilePicker)
    /// passes it on to
    /// [`FilePicker::files_arrived`](crate::filepicker::FilePicker::files_arrived),
    /// or the picker keeps showing "asking the host".
    fn files_arrived(&mut self, _dir: &Path) -> Action<Self> {
        Action::None
    }

    /// `done` bytes of the file being uploaded to `path` are there, of
    /// `total`, in the browser: large files go to a mount in
    /// parts. Nothing happens unless the view shows directories.
    fn uploading(&mut self, _path: &Path, _done: u64, _total: u64) -> Action<Self> {
        Action::None
    }

    /// The menus [`Action::Menu`] opens: the menus file, the font, and
    /// the view as [`crate::popups::MenuHost`]. The bounds given are the
    /// window's; the frontend widens them where menus float free of it.
    /// None, the default: no menus.
    fn menus(&self) -> Option<MenuContext<'_>> {
        None
    }

    /// An entry of this window's menus was chosen: run `calls`.
    fn menu_chosen(&mut self, _calls: &[Call]) -> Action<Self> {
        Action::None
    }

    /// What the menu entry under the pointer does, or None when the
    /// pointer is on no entry, for the window to show like RISC OS
    /// interactive help.
    fn menu_help(&mut self, _help: Option<String>) -> Action<Self> {
        Action::None
    }

    /// What brings this window back after the page reloads, handed to
    /// the `restore` of [`crate::frontend::run_restoring`] on the next
    /// start; [`crate::snapshot::Document`] suits a window on a file.
    /// None, the default, leaves the window out.
    fn snapshot(&self) -> Option<Vec<u8>> {
        None
    }

    /// Takes in `snapshot`, this window changed elsewhere in a shared
    /// session, keeping what is the window's own: its file, the caret,
    /// scrolling, as far as they still make sense. False, the default,
    /// if it cannot: the window then shows a view the application's
    /// `restore` makes from the snapshot.
    fn absorb(&mut self, _snapshot: &[u8]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nothing;

    #[test]
    fn actions_combine_by_significance() {
        let cases: [(Action<Nothing>, Action<Nothing>, Action<Nothing>); 7] = [
            (Action::None, Action::None, Action::None),
            (Action::None, Action::Redraw, Action::Redraw),
            (Action::Redraw, Action::None, Action::Redraw),
            (Action::Redraw, Action::Close, Action::Close),
            (Action::Close, Action::Redraw, Action::Close),
            (Action::Move, Action::Open(Box::new(Nothing)), Action::Move),
            (
                Action::Redraw,
                Action::Replace(Box::new(Nothing)),
                Action::Replace(Box::new(Nothing)),
            ),
        ];
        for (a, b, want) in cases {
            let label = format!("{a:?} and {b:?}");
            assert_eq!(a.and(b), want, "{label}");
        }
    }
}
