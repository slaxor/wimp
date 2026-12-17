// SPDX-License-Identifier: GPL-3.0-only
//! A one-line text field with a caret: typing inserts at the caret,
//! Left/Right/Home/End move it, Backspace and Delete remove around it,
//! Ctrl-U clears the field, and a click puts the caret at the nearest gap
//! between characters. Text longer than the field scrolls so the caret
//! stays in view.
//!
//! ```
//! use wimp::field::TextField;
//! use wimp::keymap::{Key, Stroke};
//!
//! let mut field = TextField::new("Pats");
//! field.key(Stroke::plain(Key::Left));
//! field.key(Stroke::plain(Key::Backspace));
//! field.insert('d');
//! assert_eq!((field.text(), field.caret()), ("Pads", 3));
//! assert!(!field.key(Stroke::plain(Key::Up)), "not a key for the field");
//! ```

use crate::canvas::{Canvas, Rect};
use crate::font::Font;
use crate::keymap::{Key, Stroke};
use crate::palette::{BLACK, GREY4, RED, WHITE};

/// Space between the field's edge and its text.
const PAD: i32 = 3;

/// The text and where the caret is, counted in characters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextField {
    text: String,
    caret: usize,
}

impl TextField {
    /// A field holding `text`, the caret at its end.
    pub fn new(text: &str) -> TextField {
        TextField {
            text: text.into(),
            caret: text.chars().count(),
        }
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the text is empty.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Where the caret is, in characters from the start.
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// Replaces the text, the caret at its end.
    pub fn set(&mut self, text: &str) {
        *self = TextField::new(text);
    }

    /// Types `c` at the caret.
    pub fn insert(&mut self, c: char) {
        self.text.insert(self.byte(self.caret), c);
        self.caret += 1;
    }

    /// Edits or moves the caret for `stroke`; false for keys the field
    /// leaves to others.
    pub fn key(&mut self, stroke: Stroke) -> bool {
        match (stroke.key, stroke.ctrl) {
            (Key::Char('u'), true) => self.set(""),
            (Key::Left, _) => self.caret = self.caret.saturating_sub(1),
            (Key::Right, _) => self.caret = (self.caret + 1).min(self.len()),
            (Key::Home, _) => self.caret = 0,
            (Key::End, _) => self.caret = self.len(),
            (Key::Space, false) => self.insert(' '),
            (Key::Backspace, _) if self.caret > 0 => {
                self.caret -= 1;
                self.text.remove(self.byte(self.caret));
            }
            (Key::Delete, _) if self.caret < self.len() => {
                self.text.remove(self.byte(self.caret));
            }
            (Key::Backspace | Key::Delete, _) => {}
            _ => return false,
        }
        true
    }

    /// Puts the caret at the gap nearest to `x` in the field drawn at `r`.
    pub fn click(&mut self, x: i32, r: Rect, font: &Font) {
        let width = font.width.max(1);
        let gap = ((x - r.x - PAD + width / 2) / width).max(0) as usize;
        self.caret = (self.first_shown(r, font) + gap).min(self.len());
    }

    /// Draws the field into `r`, with the caret when it has the focus.
    pub fn draw(&self, canvas: &mut Canvas, r: Rect, font: &Font, focused: bool) {
        canvas.fill(r, WHITE);
        canvas.bevel(r, GREY4, WHITE);
        let first = self.first_shown(r, font);
        let shown: String = self.text.chars().skip(first).take(fits(r, font)).collect();
        let (x, y) = (r.x + PAD, r.y + (r.h - font.height) / 2);
        font.draw_str(canvas, x, y, &shown, BLACK);
        if focused {
            let caret_x = x + (self.caret - first) as i32 * font.width;
            canvas.fill(Rect::new(caret_x - 1, y, 2, font.height), RED);
        }
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// Where the `n`th character starts in the text.
    fn byte(&self, n: usize) -> usize {
        self.text
            .char_indices()
            .nth(n)
            .map_or(self.text.len(), |(i, _)| i)
    }

    /// The first character shown: enough of the start scrolled away to
    /// keep the caret inside the field.
    fn first_shown(&self, r: Rect, font: &Font) -> usize {
        (self.caret + 1).saturating_sub(fits(r, font))
    }
}

/// How many characters fit into `r`.
fn fits(r: Rect, font: &Font) -> usize {
    ((r.w - 2 * PAD) / font.width.max(1)).max(1) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(key: Key) -> Stroke {
        Stroke::plain(key)
    }

    fn ctrl(c: char) -> Stroke {
        Stroke {
            key: Key::Char(c),
            ctrl: true,
            shift: false,
        }
    }

    #[test]
    fn keys_edit_at_the_caret() {
        let cases: [(&str, &[Stroke], &str, usize); 7] = [
            (
                "drawing",
                &[stroke(Key::Home), stroke(Key::Delete)],
                "rawing",
                0,
            ),
            (
                "drawing",
                &[stroke(Key::Left), stroke(Key::Backspace)],
                "drawig",
                5,
            ),
            (
                "ab",
                &[stroke(Key::Left), stroke(Key::Left), stroke(Key::Left)],
                "ab",
                0,
            ),
            ("ab", &[stroke(Key::Right)], "ab", 2),
            ("ab", &[stroke(Key::Home), stroke(Key::Space)], " ab", 1),
            ("ab", &[stroke(Key::End), stroke(Key::Delete)], "ab", 2),
            ("drawing,aff", &[ctrl('u')], "", 0),
        ];
        for (start, strokes, text, caret) in cases {
            let mut field = TextField::new(start);
            for s in strokes {
                assert!(field.key(*s), "{start}: {s:?} is the field's");
            }
            assert_eq!((field.text(), field.caret()), (text, caret), "{start}");
        }
    }

    #[test]
    fn characters_beyond_ascii_count_as_one() {
        let mut field = TextField::new("Grüße");
        for s in [stroke(Key::Left), stroke(Key::Left), stroke(Key::Backspace)] {
            field.key(s);
        }
        field.insert('ü');
        assert_eq!((field.text(), field.caret()), ("Grüße", 3));
    }

    #[test]
    fn typing_goes_in_at_the_caret() {
        let mut field = TextField::new("drwing");
        for s in [stroke(Key::Home), stroke(Key::Right), stroke(Key::Right)] {
            field.key(s);
        }
        field.insert('a');
        assert_eq!((field.text(), field.caret()), ("drawing", 3));
    }

    #[test]
    fn other_keys_are_left_alone() {
        let mut field = TextField::new("x");
        for key in [Key::Return, Key::Escape, Key::Up, Key::Tab, Key::Char('u')] {
            assert!(!field.key(stroke(key)), "{key:?}");
        }
        assert_eq!(field.text(), "x");
    }

    #[test]
    fn clicks_put_the_caret_at_the_nearest_gap() {
        let font = Font::spleen();
        let r = Rect::new(10, 0, 40 * font.width, font.height + 2 * PAD);
        let at = |gap: i32| 10 + PAD + gap * font.width;
        let cases = [
            (at(0), 0),
            (at(2) + font.width / 3, 2),
            (at(2) + 2 * font.width / 3, 3),
            (at(30), 5),
            (0, 0),
        ];
        for (x, caret) in cases {
            let mut field = TextField::new("hello");
            field.click(x, r, &font);
            assert_eq!(field.caret(), caret, "x {x}");
        }
    }

    #[test]
    fn long_text_scrolls_with_the_caret() {
        let font = Font::spleen();
        let r = Rect::new(0, 0, 10 * font.width + 2 * PAD, font.height + 2 * PAD);
        let mut field = TextField::new("a-name-much-longer-than-ten");
        assert_eq!(
            field.first_shown(r, &font),
            18,
            "the end shows, caret after it"
        );
        field.key(stroke(Key::Home));
        assert_eq!(field.first_shown(r, &font), 0);
        field.click(r.x + PAD + 4 * font.width, r, &font);
        assert_eq!(field.caret(), 4);
    }
}
