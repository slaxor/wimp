// SPDX-License-Identifier: GPL-3.0-only
//! Toolkit-independent input events.
//!
//! The front end turns window system events into [`Input`]; applications
//! only ever see these. Coordinates are logical pixels, see
//! [`crate::canvas`].

use crate::keymap::Stroke;

/// Mouse buttons by what they do: Select (left), Menu (middle), Adjust (right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// Left button: choose.
    Select,
    /// Middle button: menus.
    Menu,
    /// Right button: the other way, or keep a menu open.
    Adjust,
}

/// An input event, coordinates in logical window pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// A character typed, modifiers already applied.
    Char(char),
    /// A key that is not plain typing: arrows, function keys, Ctrl combinations.
    Key(Stroke),
    /// A mouse button went down.
    Press {
        /// Pointer x.
        x: i32,
        /// Pointer y.
        y: i32,
        /// Which button.
        button: Button,
    },
    /// Follows a `Press` when it was the `count`th click in quick succession.
    Repeat {
        /// Pointer x.
        x: i32,
        /// Pointer y.
        y: i32,
        /// 2 for a double click, 3 for a triple click.
        count: u8,
    },
    /// A mouse button went up.
    Release {
        /// Which button.
        button: Button,
    },
    /// The pointer moved.
    Motion {
        /// Pointer x.
        x: i32,
        /// Pointer y.
        y: i32,
    },
    /// The wheel turned: lines, positive is down.
    Wheel(i32),
    /// The window has a new size.
    Resize {
        /// New width.
        w: i32,
        /// New height.
        h: i32,
    },
    /// The window gained (`true`) or lost the input focus.
    Focus(bool),
    /// The window manager asks to close the window.
    CloseRequest,
}
