// SPDX-License-Identifier: GPL-3.0-only
//! File icons, drawn rather than loaded: a folder for a directory, a page
//! for a file. A file's kind ([`filetype::kind`]) colours the band at
//! the page's foot and picks the picture on it: lines for Text, shapes
//! for a DrawFile, a note for LilyPond and so on. Other filetypes show
//! their number in small hex digits and other extensions their name, so
//! files that differ only in type never look alike.

use crate::canvas::{Canvas, Rect};
use crate::filetype;
use crate::font::Font;
use crate::palette::{
    ARMY_GREEN, BLACK, CREAM, GREEN, GREY1, GREY3, GREY6, LIGHT_BLUE, ORANGE, RED, WHITE, YELLOW,
};

/// An 8 by 8 picture, a row per byte, the left pixel the top bit.
type Picture = [u8; 8];

const LINES: Picture = [0x00, 0x7e, 0x00, 0x7c, 0x00, 0x7e, 0x00, 0x70];
const SHAPES: Picture = [0x10, 0x28, 0x44, 0xfe, 0x0e, 0x11, 0x11, 0x0e];
const BOXES: Picture = [0xee, 0xaa, 0xee, 0x00, 0xee, 0xaa, 0xee, 0x00];
const NOTE: Picture = [0x0c, 0x0a, 0x09, 0x08, 0x08, 0x78, 0xf8, 0x70];
const LANDSCAPE: Picture = [0x06, 0x06, 0x00, 0x20, 0x74, 0xfe, 0xff, 0x00];
const CURVE: Picture = [0xc0, 0x20, 0x10, 0x10, 0x08, 0x08, 0x04, 0x03];
const LETTER_P: Picture = [0x78, 0x44, 0x44, 0x78, 0x40, 0x40, 0x40, 0x00];
const PROMPT: Picture = [0x40, 0x20, 0x10, 0x20, 0x40, 0x00, 0x1e, 0x00];
const BITS: Picture = [0xaa, 0x00, 0x55, 0x00, 0xaa, 0x00, 0x55, 0x00];
const TAGS: Picture = [0x00, 0x24, 0x42, 0x81, 0x42, 0x24, 0x00, 0x00];
const GRID: Picture = [0xff, 0x91, 0xff, 0x91, 0xff, 0x91, 0xff, 0x00];
const NODES: Picture = [0xc3, 0xc3, 0x24, 0x18, 0x18, 0x3c, 0x3c, 0x00];

/// Pictures and band colours by kind.
const LOOKS: &[(&[&str], Picture, u32)] = &[
    (&["fff", "txt", "md"], LINES, WHITE),
    (&["aff"], SHAPES, LIGHT_BLUE),
    (&["810"], BOXES, YELLOW),
    (&["a9e"], NODES, ARMY_GREEN),
    (&["ly"], NOTE, GREEN),
    (
        &["ff9", "c85", "b60", "png", "jpg", "jpeg", "gif"],
        LANDSCAPE,
        ORANGE,
    ),
    (&["aad", "svg"], CURVE, ORANGE),
    (&["adf", "pdf"], LETTER_P, RED),
    (&["feb", "sh"], PROMPT, GREY1),
    (&["ffd"], BITS, GREY3),
    (&["faf", "html", "htm"], TAGS, GREY1),
    (&["dfe", "csv"], GRID, GREY1),
];

/// Hex digits 3 wide and 5 high, a row per entry, the left pixel the
/// third bit.
const DIGITS: [[u8; 5]; 16] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 2, 2, 2],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
    [2, 5, 7, 5, 5],
    [6, 5, 6, 5, 6],
    [7, 4, 4, 4, 7],
    [6, 5, 5, 5, 6],
    [7, 4, 7, 4, 7],
    [7, 4, 7, 4, 4],
];

/// The colour of the band of a file of `kind`; grey for kinds without
/// a look of their own.
pub fn band(kind: &str) -> u32 {
    look(kind).map_or(GREY3, |(_, colour)| colour)
}

/// Draws the icon of the file or directory `name` in the square `r`.
pub fn draw(canvas: &mut Canvas, r: Rect, name: &str, dir: bool, font: &Font) {
    if dir {
        folder(canvas, r);
    } else {
        page(canvas, r, &filetype::kind(name), font);
    }
}

fn look(kind: &str) -> Option<(Picture, u32)> {
    LOOKS
        .iter()
        .find(|(kinds, _, _)| kinds.contains(&kind))
        .map(|(_, picture, colour)| (*picture, *colour))
}

fn folder(canvas: &mut Canvas, r: Rect) {
    let tab = Rect::new(r.x + 1, r.y + r.h / 6, r.w / 2, r.h / 6 + 1);
    let body = Rect::new(
        r.x + 1,
        tab.bottom() - 1,
        r.w - 2,
        r.h - tab.bottom() + r.y - r.h / 8,
    );
    canvas.fill(tab, CREAM);
    canvas.frame(tab, GREY6);
    canvas.fill(body, ORANGE);
    canvas.frame(body, GREY6);
}

fn page(canvas: &mut Canvas, r: Rect, kind: &str, font: &Font) {
    let w = r.w * 3 / 4;
    let sheet = Rect::new(r.x + (r.w - w) / 2, r.y, w, r.h);
    canvas.fill(sheet, WHITE);
    let band_h = (r.h / 4).max(2);
    let strip = Rect::new(sheet.x, sheet.bottom() - band_h, sheet.w, band_h);
    canvas.fill(strip, band(kind));
    canvas.frame(sheet, BLACK);
    let face = Rect::new(sheet.x + 1, sheet.y + 2, sheet.w - 2, sheet.h - band_h - 3);
    match look(kind) {
        Some((picture, _)) => draw_picture(canvas, face, &picture),
        None => match hex(kind) {
            Some(digits) => draw_digits(canvas, face, &digits),
            None => label(canvas, face, kind, font),
        },
    }
}

/// The three digits of a filetype written as a kind (`123`).
fn hex(kind: &str) -> Option<[usize; 3]> {
    let mut digits = [0; 3];
    let mut chars = kind.chars();
    for d in &mut digits {
        *d = chars.next()?.to_digit(16)? as usize;
    }
    chars.next().is_none().then_some(digits)
}

/// `picture`, as large as fits in `face` at a whole scale, centred.
fn draw_picture(canvas: &mut Canvas, face: Rect, picture: &Picture) {
    let scale = face.w.min(face.h) / 8;
    if scale < 1 {
        return;
    }
    let x0 = face.x + (face.w - 8 * scale) / 2;
    let y0 = face.y + (face.h - 8 * scale) / 2;
    for (row, bits) in (0..).zip(picture) {
        for col in 0..8 {
            if bits & (0x80 >> col) != 0 {
                let dot = Rect::new(x0 + col * scale, y0 + row * scale, scale, scale);
                canvas.fill(dot, BLACK);
            }
        }
    }
}

/// Three hex digits side by side, as large as fit in `face`; on small
/// icons without gaps.
fn draw_digits(canvas: &mut Canvas, face: Rect, digits: &[usize; 3]) {
    let gap = i32::from(face.w >= 11);
    let width = 9 + 2 * gap;
    let scale = (face.w / width).min(face.h / 5);
    if scale < 1 {
        return;
    }
    let x0 = face.x + (face.w - width * scale) / 2;
    let y0 = face.y + (face.h - 5 * scale) / 2;
    for (n, &digit) in (0..).zip(digits) {
        for (row, bits) in (0..).zip(&DIGITS[digit]) {
            for col in 0..3 {
                if bits & (4 >> col) != 0 {
                    let x = x0 + ((3 + gap) * n + col) * scale;
                    canvas.fill(Rect::new(x, y0 + row * scale, scale, scale), BLACK);
                }
            }
        }
    }
}

/// `kind` written in `font`, where it fits.
fn label(canvas: &mut Canvas, face: Rect, kind: &str, font: &Font) {
    let text: String = kind.chars().take(3).collect();
    let width = font.str_width(&text);
    if !text.is_empty() && width <= face.w && font.height <= face.h {
        let x = face.x + (face.w - width) / 2;
        font.draw_str(canvas, x, face.y, &text, BLACK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(name: &str, dir: bool, size: i32) -> Vec<u32> {
        let side = u32::try_from(size).expect("positive");
        let mut px = vec![0x123456; (side * side) as usize];
        let mut canvas = Canvas::new(&mut px, side, side);
        draw(
            &mut canvas,
            Rect::new(0, 0, size, size),
            name,
            dir,
            &Font::spleen(),
        );
        px
    }

    #[test]
    fn kinds_colour_their_band() {
        let cases = [
            ("Music", true, ORANGE),
            ("logo,aff", false, LIGHT_BLUE),
            ("ode.ly", false, GREEN),
            ("photo.jpeg", false, ORANGE),
            ("notes", false, WHITE),
            ("thing,123", false, GREY3),
            ("lan,a9e", false, ARMY_GREEN),
        ];
        for (name, dir, colour) in cases {
            for size in [16, 34] {
                assert!(drawn(name, dir, size).contains(&colour), "{name} at {size}");
            }
        }
    }

    #[test]
    fn files_that_differ_only_in_type_look_different() {
        let names = [
            "logo,aff", "logo,fff", "logo,810", "logo,a9e", "logo,123", "logo,124", "logo",
        ];
        for size in [16, 34] {
            for (i, a) in names.iter().enumerate() {
                for b in &names[i + 1..] {
                    let same = drawn(a, false, size) == drawn(b, false, size);
                    let alike = *a == "logo,fff" && *b == "logo";
                    assert_eq!(same, alike, "{a} and {b} at {size}");
                }
            }
        }
    }
}
