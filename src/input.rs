//! Toolkit-independent input events.

use crate::keymap::Stroke;

/// Mouse buttons by their RISC OS names (left, middle, right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Select,
    Menu,
    Adjust,
}

/// An input event, coordinates in logical window pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Char(char),
    Key(Stroke),
    Press {
        x: i32,
        y: i32,
        button: Button,
    },
    /// Follows a `Press` when it was the `count`th click in quick succession.
    Repeat {
        x: i32,
        y: i32,
        count: u8,
    },
    Release {
        button: Button,
    },
    Motion {
        x: i32,
        y: i32,
    },
    Wheel(i32),
    Resize {
        w: i32,
        h: i32,
    },
    Focus(bool),
    /// The window manager asks to close the window.
    CloseRequest,
}
