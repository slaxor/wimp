// SPDX-License-Identifier: GPL-3.0-only
//! A box that asks before going on: a title, a message and a row of
//! buttons, drawn over the middle of the window. Return takes the
//! highlighted button (the default to begin with), Left/Right/Tab move
//! the highlight, Escape and closing the window take the cancel button,
//! a button's first letter takes that button, and Select on a button
//! takes it.
//!
//! ```
//! use wimp::canvas::Rect;
//! use wimp::dialog::{Dialog, DialogEvent};
//! use wimp::font::Font;
//! use wimp::input::Input;
//! use wimp::keymap::{Key, Stroke};
//!
//! #[derive(Clone, Copy, Debug, PartialEq, Eq)]
//! enum Close { Discard, Cancel, Save }
//!
//! let ask = || {
//!     Dialog::new("notes,fff", "Save the changes before closing?")
//!         .button("Discard", Close::Discard)
//!         .button("Cancel", Close::Cancel)
//!         .cancel()
//!         .button("Save", Close::Save)
//!         .default()
//! };
//! let (window, font) = (Rect::new(0, 0, 640, 480), Font::spleen());
//! let cases = [
//!     (Input::Key(Stroke::plain(Key::Return)), Close::Save),
//!     (Input::Key(Stroke::plain(Key::Escape)), Close::Cancel),
//!     (Input::CloseRequest, Close::Cancel),
//!     (Input::Char('d'), Close::Discard),
//! ];
//! for (input, answer) in cases {
//!     assert_eq!(ask().handle(input, window, &font), DialogEvent::Chosen(answer));
//! }
//! ```

use crate::button;
use crate::canvas::{Canvas, Rect};
use crate::font::Font;
use crate::input::{Button, Input};
use crate::keymap::{Key, Stroke};
use crate::palette::{BLACK, CREAM, GREY1};

const PAD: i32 = 6;

/// What a [`Dialog`] makes of an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogEvent<T> {
    /// Nothing to do.
    None,
    /// The dialog changed: draw it again.
    Redraw,
    /// A button was chosen; the dialog is done.
    Chosen(T),
}

/// The box: its texts and buttons, each button with the answer it gives.
#[derive(Clone, Debug)]
pub struct Dialog<T> {
    title: String,
    message: String,
    buttons: Vec<(String, T)>,
    highlighted: usize,
    cancel: usize,
}

struct Geometry {
    panel: Rect,
    lines: Vec<String>,
    buttons: Vec<Rect>,
}

impl<T: Copy> Dialog<T> {
    /// A box with `title` and `message` and no buttons yet.
    pub fn new(title: &str, message: &str) -> Dialog<T> {
        Dialog {
            title: title.into(),
            message: message.into(),
            buttons: Vec::new(),
            highlighted: 0,
            cancel: 0,
        }
    }

    /// Adds a button, left to right.
    pub fn button(mut self, label: &str, answer: T) -> Dialog<T> {
        self.buttons.push((label.into(), answer));
        self
    }

    /// Makes the last button added the one Return takes.
    pub fn default(mut self) -> Dialog<T> {
        self.highlighted = self.buttons.len().saturating_sub(1);
        self
    }

    /// Makes the last button added the one Escape takes.
    pub fn cancel(mut self) -> Dialog<T> {
        self.cancel = self.buttons.len().saturating_sub(1);
        self
    }

    /// Handles input while the box is open; `bounds` is the window.
    pub fn handle(&mut self, input: Input, bounds: Rect, font: &Font) -> DialogEvent<T> {
        match input {
            Input::Key(stroke) => self.key(stroke),
            Input::Char(c) => self.letter(c),
            Input::Press {
                x,
                y,
                button: Button::Select | Button::Adjust,
            } => self
                .geometry(bounds, font)
                .buttons
                .iter()
                .position(|r| r.contains(x, y))
                .map_or(DialogEvent::None, |i| self.choose(i)),
            Input::CloseRequest => self.choose(self.cancel),
            _ => DialogEvent::None,
        }
    }

    fn key(&mut self, stroke: Stroke) -> DialogEvent<T> {
        let count = self.buttons.len().max(1);
        match stroke.key {
            Key::Return => return self.choose(self.highlighted),
            Key::Escape => return self.choose(self.cancel),
            Key::Left => self.highlighted = (self.highlighted + count - 1) % count,
            Key::Right | Key::Tab => self.highlighted = (self.highlighted + 1) % count,
            _ => return DialogEvent::None,
        }
        DialogEvent::Redraw
    }

    fn letter(&mut self, c: char) -> DialogEvent<T> {
        let first = |label: &str| {
            label
                .chars()
                .next()
                .map(|l| l.to_lowercase().eq(c.to_lowercase()))
        };
        self.buttons
            .iter()
            .position(|(label, _)| first(label) == Some(true))
            .map_or(DialogEvent::None, |i| self.choose(i))
    }

    fn choose(&self, i: usize) -> DialogEvent<T> {
        self.buttons
            .get(i)
            .map_or(DialogEvent::None, |(_, answer)| {
                DialogEvent::Chosen(*answer)
            })
    }

    fn geometry(&self, bounds: Rect, font: &Font) -> Geometry {
        let line = font.height + 2 * PAD;
        let button_w = self
            .buttons
            .iter()
            .map(|(label, _)| button::width(font, label))
            .max()
            .unwrap_or(0);
        let buttons_w = self.buttons.len() as i32 * (button_w + PAD) - PAD;
        let widest = (bounds.w - 4 * PAD).max(buttons_w);
        let text_w = font.str_width(&self.message);
        let w = (text_w.max(buttons_w) + 4 * PAD)
            .min(widest + 2 * PAD)
            .max(buttons_w + 2 * PAD);
        let lines = wrap(
            &self.message,
            ((w - 4 * PAD) / font.width.max(1)).max(1) as usize,
        );
        let h = line + PAD + lines.len() as i32 * font.height + 2 * PAD + line + PAD;
        let panel = Rect::new(
            bounds.x + (bounds.w - w) / 2,
            bounds.y + (bounds.h - h) / 2,
            w,
            h,
        );
        let y = panel.bottom() - PAD - line;
        let buttons = (0..self.buttons.len() as i32)
            .map(|i| {
                let x = panel.right() - PAD - buttons_w + i * (button_w + PAD);
                Rect::new(x, y, button_w, line)
            })
            .collect();
        Geometry {
            panel,
            lines,
            buttons,
        }
    }

    /// Draws the box over the window.
    pub fn draw(&self, canvas: &mut Canvas, bounds: Rect, font: &Font) {
        let g = self.geometry(bounds, font);
        let p = g.panel;
        canvas.fill(p, GREY1);
        canvas.frame(p, BLACK);
        let title_bar = Rect::new(p.x + 1, p.y + 1, p.w - 2, font.height + 2 * PAD - 1);
        canvas.fill(title_bar, CREAM);
        let title_x = title_bar.x + (title_bar.w - font.str_width(&self.title)) / 2;
        font.draw_str(canvas, title_x, title_bar.y + PAD, &self.title, BLACK);
        let mut y = title_bar.bottom() + PAD + PAD / 2;
        for text in &g.lines {
            font.draw_str(canvas, p.x + 2 * PAD, y, text, BLACK);
            y += font.height;
        }
        for (i, (r, (label, _))) in g.buttons.iter().zip(&self.buttons).enumerate() {
            button::draw(canvas, *r, font, label, i == self.highlighted);
        }
    }
}

/// `text` in lines of at most `width` characters, broken between words
/// where it can be; its own line breaks kept.
fn wrap(text: &str, width: usize) -> Vec<String> {
    text.split('\n')
        .flat_map(|line| wrap_line(line, width))
        .collect()
}

fn wrap_line(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let wanted = line.chars().count() + usize::from(!line.is_empty()) + word.chars().count();
        if !line.is_empty() && wanted > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
        while line.chars().count() > width {
            let rest: String = line.chars().skip(width).collect();
            lines.push(line.chars().take(width).collect());
            line = rest;
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Answer {
        Discard,
        Cancel,
        Save,
    }

    fn unsaved() -> Dialog<Answer> {
        Dialog::new("rsdraw", "Drawing modified: save it before closing?")
            .button("Discard", Answer::Discard)
            .button("Cancel", Answer::Cancel)
            .cancel()
            .button("Save", Answer::Save)
            .default()
    }

    fn plain(key: Key) -> Input {
        Input::Key(Stroke::plain(key))
    }

    #[test]
    fn keys_and_letters_answer() {
        let cases = [
            (vec![plain(Key::Return)], Answer::Save),
            (vec![plain(Key::Escape)], Answer::Cancel),
            (vec![Input::CloseRequest], Answer::Cancel),
            (vec![plain(Key::Left), plain(Key::Return)], Answer::Cancel),
            (vec![plain(Key::Tab), plain(Key::Return)], Answer::Discard),
            (vec![Input::Char('d')], Answer::Discard),
            (vec![Input::Char('S')], Answer::Save),
        ];
        let (bounds, font) = (Rect::new(0, 0, 640, 480), Font::spleen());
        for (inputs, want) in cases {
            let mut dialog = unsaved();
            let got = inputs
                .iter()
                .map(|i| dialog.handle(*i, bounds, &font))
                .last()
                .expect("one input at least");
            assert_eq!(got, DialogEvent::Chosen(want), "{inputs:?}");
        }
    }

    #[test]
    fn select_on_a_button_answers() {
        let (bounds, font) = (Rect::new(0, 0, 640, 480), Font::spleen());
        let mut dialog = unsaved();
        let g = dialog.geometry(bounds, &font);
        let answers = [Answer::Discard, Answer::Cancel, Answer::Save];
        for (r, want) in g.buttons.iter().zip(answers) {
            let press = Input::Press {
                x: r.x + r.w / 2,
                y: r.y + r.h / 2,
                button: Button::Select,
            };
            assert_eq!(
                dialog.handle(press, bounds, &font),
                DialogEvent::Chosen(want)
            );
        }
        let outside = Input::Press {
            x: 1,
            y: 1,
            button: Button::Select,
        };
        assert_eq!(dialog.handle(outside, bounds, &font), DialogEvent::None);
    }

    #[test]
    fn messages_wrap_between_words() {
        let cases = [
            ("short", 10, vec!["short"]),
            (
                "save it before closing",
                10,
                vec!["save it", "before", "closing"],
            ),
            (
                "averyveryverylongword",
                8,
                vec!["averyver", "yverylon", "gword"],
            ),
            ("", 10, vec![""]),
            (
                "rsfiler 0.1.0\nwimp 0.2.4",
                20,
                vec!["rsfiler 0.1.0", "wimp 0.2.4"],
            ),
            ("a\n\nb", 20, vec!["a", "", "b"]),
        ];
        for (text, width, want) in cases {
            assert_eq!(wrap(text, width), want, "{text}");
        }
    }

    #[test]
    fn fits_small_windows() {
        let font = Font::spleen();
        for (w, h) in [(640, 480), (200, 120)] {
            let bounds = Rect::new(0, 0, w, h);
            let mut px = vec![0u32; (w * h) as usize];
            let mut canvas = Canvas::new(&mut px, w as u32, h as u32);
            unsaved().draw(&mut canvas, bounds, &font);
            let g = unsaved().geometry(bounds, &font);
            assert!(g.buttons.iter().all(|b| b.x >= g.panel.x), "{w}x{h}");
        }
    }
}
