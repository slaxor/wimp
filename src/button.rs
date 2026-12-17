// SPDX-License-Identifier: GPL-3.0-only
//! Action buttons as in RISC OS dialogue boxes: grey, raised, the label
//! in the middle; the default one, which Return takes, has a black
//! frame around it.
//!
//! ```
//! use wimp::button;
//! use wimp::canvas::{Canvas, Rect};
//! use wimp::font::Font;
//! use wimp::palette::{BLACK, GREY2};
//!
//! let font = Font::spleen();
//! let r = Rect::new(4, 4, button::width(&font, "Send"), button::height(&font));
//! let mut pixels = vec![0; 80 * 40];
//! button::draw(&mut Canvas::new(&mut pixels, 80, 40), r, &font, "Send", true);
//! assert_eq!(pixels[2 * 80 + 2], BLACK, "the default frame");
//! assert_eq!(pixels[(r.y + 2) as usize * 80 + (r.x + 2) as usize], GREY2);
//! ```

use crate::canvas::{Canvas, Rect};
use crate::font::Font;
use crate::palette::{BLACK, GREY2, WHITE};

/// Space between the label and the button's edge.
const PAD: i32 = 6;

/// The width a button needs for `label`.
pub fn width(font: &Font, label: &str) -> i32 {
    font.str_width(label) + 4 * PAD
}

/// The height of a button.
pub fn height(font: &Font) -> i32 {
    font.height + 2 * PAD
}

/// Draws a button filling `r`, with a frame around it if it is the
/// default.
pub fn draw(canvas: &mut Canvas, r: Rect, font: &Font, label: &str, default: bool) {
    canvas.fill(r, GREY2);
    canvas.bevel(r, WHITE, BLACK);
    if default {
        canvas.frame(Rect::new(r.x - 2, r.y - 2, r.w + 4, r.h + 4), BLACK);
    }
    let x = r.x + (r.w - font.str_width(label)) / 2;
    let y = r.y + (r.h - font.height) / 2;
    font.draw_str(canvas, x, y, label, BLACK);
}
