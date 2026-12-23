// SPDX-License-Identifier: GPL-3.0-only
//! Translation of winit input into [`crate::input::Input`].

use crate::time::{Duration, Instant};

use crate::input::{Button, Input};
use crate::keymap::{Key, Stroke};
use winit::event::{KeyEvent, MouseButton, MouseScrollDelta};
use winit::keyboard::{Key as WKey, ModifiersState, NamedKey};
use winit::window::WindowId;

const MULTI_CLICK_TIME: Duration = Duration::from_millis(400);
const MULTI_CLICK_SLOP: i32 = 4;

/// The last mouse press, to count double and triple clicks.
pub(super) struct Click {
    at: Instant,
    window: WindowId,
    pos: (i32, i32),
    button: Button,
    pub count: u8,
}

impl Click {
    /// Records a press, counting it as a repeat of `last` if close enough.
    pub(super) fn after(
        last: Option<&Click>,
        window: WindowId,
        pos: (i32, i32),
        button: Button,
    ) -> Click {
        let count = match last {
            Some(c) if c.follows(window, pos, button) => c.count % 3 + 1,
            _ => 1,
        };
        Click {
            at: Instant::now(),
            window,
            pos,
            button,
            count,
        }
    }

    fn follows(&self, window: WindowId, pos: (i32, i32), button: Button) -> bool {
        let near = (self.pos.0 - pos.0).abs() <= MULTI_CLICK_SLOP
            && (self.pos.1 - pos.1).abs() <= MULTI_CLICK_SLOP;
        near && window == self.window
            && button == self.button
            && self.at.elapsed() <= MULTI_CLICK_TIME
    }
}

/// What a mouse button does: Select, Menu or Adjust.
pub(super) fn map_button(button: MouseButton) -> Option<Button> {
    match button {
        MouseButton::Left => Some(Button::Select),
        MouseButton::Middle => Some(Button::Menu),
        MouseButton::Right => Some(Button::Adjust),
        _ => None,
    }
}

/// Lines to scroll for a wheel event.
pub(super) fn wheel_lines(delta: MouseScrollDelta) -> i32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => y.round() as i32,
        MouseScrollDelta::PixelDelta(p) => (p.y / 16.0).round() as i32,
    }
}

/// Named keys and Ctrl combinations become strokes, anything else text.
/// On macOS Cmd counts as Ctrl.
pub(super) fn map_key(event: &KeyEvent, mods: ModifiersState) -> Vec<Input> {
    let cmd = cfg!(target_os = "macos") && mods.super_key();
    let (shift, ctrl) = (mods.shift_key(), mods.control_key() || cmd);
    let stroke = |key| vec![Input::Key(Stroke { key, shift, ctrl })];
    match &event.logical_key {
        WKey::Named(NamedKey::Space) if ctrl => stroke(Key::Space),
        WKey::Named(named) => match map_named(*named) {
            Some(key) => stroke(key),
            None if ctrl => Vec::new(),
            None => text_input(event),
        },
        WKey::Character(s) if ctrl => match s.chars().next() {
            Some(c) if c.is_ascii_alphanumeric() => stroke(Key::Char(c.to_ascii_lowercase())),
            _ => Vec::new(),
        },
        _ if ctrl => Vec::new(),
        _ => text_input(event),
    }
}

fn text_input(event: &KeyEvent) -> Vec<Input> {
    let text = event.text.as_deref().unwrap_or_default();
    text.chars()
        .filter(|c| !c.is_control())
        .map(Input::Char)
        .collect()
}

fn map_named(key: NamedKey) -> Option<Key> {
    Some(match key {
        NamedKey::ArrowLeft => Key::Left,
        NamedKey::ArrowRight => Key::Right,
        NamedKey::ArrowUp => Key::Up,
        NamedKey::ArrowDown => Key::Down,
        NamedKey::Home => Key::Home,
        NamedKey::End => Key::End,
        NamedKey::PageUp => Key::PageUp,
        NamedKey::PageDown => Key::PageDown,
        NamedKey::Backspace => Key::Backspace,
        NamedKey::Delete => Key::Delete,
        NamedKey::Insert => Key::Insert,
        NamedKey::Enter => Key::Return,
        NamedKey::Tab => Key::Tab,
        NamedKey::Escape => Key::Escape,
        NamedKey::F1 => Key::F(1),
        NamedKey::F2 => Key::F(2),
        NamedKey::F3 => Key::F(3),
        NamedKey::F4 => Key::F(4),
        NamedKey::F5 => Key::F(5),
        NamedKey::F6 => Key::F(6),
        NamedKey::F7 => Key::F(7),
        NamedKey::F8 => Key::F(8),
        NamedKey::F9 => Key::F(9),
        NamedKey::F10 => Key::F(10),
        NamedKey::F11 => Key::F(11),
        NamedKey::F12 => Key::F(12),
        _ => return None,
    })
}

/// What a soft keyboard's text field always holds, so that Backspace
/// has something to take away: the field's changes are the typing.
#[cfg_attr(
    not(any(test, target_arch = "wasm32")),
    expect(dead_code, reason = "only the browser has a soft keyboard")
)]
pub(super) const SOFT_FIELD: &str = " ";

/// What became of the field, from [`SOFT_FIELD`] to `value`, as typing:
/// what was added, or a Backspace for the space taken away and what is
/// there instead.
#[cfg_attr(
    not(any(test, target_arch = "wasm32")),
    expect(dead_code, reason = "only the browser has a soft keyboard")
)]
pub(super) fn soft_typed(value: &str) -> Vec<Input> {
    let backspace = Input::Key(Stroke {
        key: Key::Backspace,
        shift: false,
        ctrl: false,
    });
    match value.strip_prefix(SOFT_FIELD) {
        Some(added) => added
            .chars()
            .map(|c| match c {
                '\n' => Input::Key(Stroke {
                    key: Key::Return,
                    shift: false,
                    ctrl: false,
                }),
                c => Input::Char(c),
            })
            .collect(),
        None => std::iter::once(backspace)
            .chain(value.chars().map(Input::Char))
            .collect(),
    }
}

/// The key a soft keyboard's `keydown` names, `key` as the browser
/// spells it, for the keys that type nothing into the field.
#[cfg_attr(
    not(any(test, target_arch = "wasm32")),
    expect(dead_code, reason = "only the browser has a soft keyboard")
)]
pub(super) fn soft_key(key: &str) -> Option<Key> {
    Some(match key {
        "Enter" => Key::Return,
        "Tab" => Key::Tab,
        "Escape" => Key::Escape,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "ArrowLeft" => Key::Left,
        "ArrowRight" => Key::Right,
        "ArrowUp" => Key::Up,
        "ArrowDown" => Key::Down,
        "Home" => Key::Home,
        "End" => Key::End,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key) -> Input {
        Input::Key(Stroke {
            key,
            shift: false,
            ctrl: false,
        })
    }

    #[test]
    fn soft_keyboard_changes_become_typing() {
        let cases = [
            (" a", vec![Input::Char('a')]),
            (" hé", vec![Input::Char('h'), Input::Char('é')]),
            (" a\n", vec![Input::Char('a'), key(Key::Return)]),
            ("", vec![key(Key::Backspace)]),
            ("x", vec![key(Key::Backspace), Input::Char('x')]),
            (" ", vec![]),
        ];
        for (value, want) in cases {
            assert_eq!(soft_typed(value), want, "{value:?}");
        }
    }

    #[test]
    fn soft_keys_are_named_as_browsers_name_them() {
        let cases = [
            ("Enter", Some(Key::Return)),
            ("ArrowLeft", Some(Key::Left)),
            ("Backspace", Some(Key::Backspace)),
            ("a", None),
            ("Unidentified", None),
        ];
        for (name, want) in cases {
            assert_eq!(soft_key(name), want, "{name}");
        }
    }
}
