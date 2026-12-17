// SPDX-License-Identifier: GPL-3.0-only
//! RISC OS 3.5+ style window furniture: tool icons, title bar, scroll bars.
//!
//! A window is its [`Layout`]: where each [`Part`] is, and which part a
//! click hit. The application draws the work area, then the furniture
//! around it.
//!
//! ```
//! use wimp::canvas::Canvas;
//! use wimp::font::Font;
//! use wimp::furniture::{self, Extent, Furniture, Layout, Part};
//!
//! let layout = Layout { w: 320, h: 200 };
//! assert_eq!(layout.hit(5, 5), Some(Part::Back));
//! assert_eq!(layout.hit(160, 100), Some(Part::Work));
//!
//! let lines = Extent { total: 120, visible: 10, offset: 0 };
//! let mut pixels = vec![0; 320 * 200];
//! let mut canvas = Canvas::new(&mut pixels, 320, 200);
//! let window = Furniture {
//!     title: "notes,fff",
//!     focused: true,
//!     vertical: lines,
//!     horizontal: Extent { total: 1, visible: 1, offset: 0 },
//! };
//! furniture::draw(&mut canvas, &layout, &Font::spleen(), &window);
//! ```

use crate::canvas::{Canvas, Rect};
use crate::font::Font;
use crate::palette::{BLACK, CREAM, GREY1, GREY3, GREY4, WHITE};

/// Edge length of tool icons and width of scroll bars, border included.
pub const TOOL: i32 = 22;

/// A clickable region of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The back icon, top left.
    Back,
    /// The close icon.
    Close,
    /// The title bar.
    Title,
    /// The toggle-size icon, top right.
    Toggle,
    /// The scroll-up arrow.
    Up,
    /// The scroll-down arrow.
    Down,
    /// The vertical scroll well, slider included.
    VWell,
    /// The scroll-left arrow.
    Left,
    /// The scroll-right arrow.
    Right,
    /// The horizontal scroll well, slider included.
    HWell,
    /// The resize icon, bottom right.
    Resize,
    /// The work area: what the application draws.
    Work,
}

const HIT_ORDER: [Part; 12] = [
    Part::Back,
    Part::Close,
    Part::Toggle,
    Part::Title,
    Part::Up,
    Part::Down,
    Part::Resize,
    Part::Left,
    Part::Right,
    Part::VWell,
    Part::HWell,
    Part::Work,
];

/// Geometry of a window of `w` x `h` pixels. Neighbouring parts overlap by
/// one pixel so they share a single black border line, as on RISC OS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Window width.
    pub w: i32,
    /// Window height.
    pub h: i32,
}

impl Layout {
    /// Rectangle of `part`, border included.
    pub fn rect(&self, part: Part) -> Rect {
        let (w, h, t) = (self.w, self.h, TOOL);
        match part {
            Part::Back => Rect::new(0, 0, t, t),
            Part::Close => Rect::new(t - 1, 0, t, t),
            Part::Title => Rect::new(2 * t - 2, 0, w - 3 * t + 3, t),
            Part::Toggle => Rect::new(w - t, 0, t, t),
            Part::Up => Rect::new(w - t, t - 1, t, t),
            Part::Down => Rect::new(w - t, h - 2 * t + 1, t, t),
            Part::VWell => Rect::new(w - t, 2 * t - 2, t, h - 4 * t + 4),
            Part::Left => Rect::new(0, h - t, t, t),
            Part::Right => Rect::new(w - 2 * t + 1, h - t, t, t),
            Part::HWell => Rect::new(t - 1, h - t, w - 3 * t + 3, t),
            Part::Resize => Rect::new(w - t, h - t, t, t),
            Part::Work => Rect::new(0, t - 1, w - t + 1, h - 2 * t + 2),
        }
    }

    /// Text area inside the work area's border.
    pub fn work_inner(&self) -> Rect {
        self.rect(Part::Work).inset(1)
    }

    /// The part under (`x`, `y`), if any.
    pub fn hit(&self, x: i32, y: i32) -> Option<Part> {
        HIT_ORDER.into_iter().find(|p| self.rect(*p).contains(x, y))
    }
}

/// Extent of a document along one axis, in arbitrary units (lines, columns).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extent {
    /// The whole document.
    pub total: i32,
    /// The part of it in view.
    pub visible: i32,
    /// Where the view starts.
    pub offset: i32,
}

/// Everything furniture drawing needs to know about a window.
pub struct Furniture<'a> {
    /// Shown in the title bar.
    pub title: &'a str,
    /// Whether the window has the input focus: a cream title bar.
    pub focused: bool,
    /// Drives the vertical scroll bar.
    pub vertical: Extent,
    /// Drives the horizontal scroll bar.
    pub horizontal: Extent,
}

#[derive(Clone, Copy)]
enum Orient {
    Up,
    Down,
    Left,
    Right,
}

const CLOSE: &[&str] = &[
    "XX......XX",
    "XXX....XXX",
    ".XXX..XXX.",
    "..XXXXXX..",
    "...XXXX...",
    "...XXXX...",
    "..XXXXXX..",
    ".XXX..XXX.",
    "XXX....XXX",
    "XX......XX",
];

const BACK: &[&str] = &[
    "XXXXXXX...",
    "X.....X...",
    "X.....X...",
    "X..XXXXXXX",
    "X..XoooooX",
    "X..XoooooX",
    "XXXXoooooX",
    "...XoooooX",
    "...XoooooX",
    "...XXXXXXX",
];

const TOGGLE: &[&str] = &[
    "XXXXXXXXXX",
    "X....XXXXX",
    "X....XoooX",
    "X....XoooX",
    "X....XXXXX",
    "X........X",
    "X........X",
    "X........X",
    "X........X",
    "XXXXXXXXXX",
];

const ARROW: &[&str] = &[
    "....XX....",
    "...XXXX...",
    "..XXXXXX..",
    ".XXXXXXXX.",
    "XXXXXXXXXX",
];

const RESIZE: &[&str] = &[
    "XXXXX.....",
    "XoooX.....",
    "XoooX.....",
    "XoooX.....",
    "XXXXX.....",
    ".....X....",
    "......X..X",
    ".......X.X",
    "........XX",
    "......XXXX",
];

const TICK: &[&str] = &[
    "......X", ".....XX", "X...XX.", "XX.XX..", ".XXX...", "..X....",
];

const TOOLS: [(Part, &[&str], Orient); 8] = [
    (Part::Back, BACK, Orient::Up),
    (Part::Close, CLOSE, Orient::Up),
    (Part::Toggle, TOGGLE, Orient::Up),
    (Part::Up, ARROW, Orient::Up),
    (Part::Down, ARROW, Orient::Down),
    (Part::Left, ARROW, Orient::Left),
    (Part::Right, ARROW, Orient::Right),
    (Part::Resize, RESIZE, Orient::Up),
];

/// Draws all furniture of a window around its (already drawn) work area.
pub fn draw(canvas: &mut Canvas, layout: &Layout, font: &Font, f: &Furniture) {
    canvas.frame(layout.rect(Part::Work), BLACK);
    for (part, icon, orient) in TOOLS {
        draw_tool(canvas, layout.rect(part), icon, orient);
    }
    draw_title(canvas, layout.rect(Part::Title), font, f.title, f.focused);
    draw_well(canvas, layout.rect(Part::VWell), f.vertical, true);
    draw_well(canvas, layout.rect(Part::HWell), f.horizontal, false);
}

/// Draws a right-pointing arrow centred in `r`, as used for submenu marks.
pub fn draw_submenu_arrow(canvas: &mut Canvas, r: Rect, colour: u32) {
    draw_icon(canvas, r, ARROW, Orient::Right, colour);
}

/// Draws a menu tick mark centred in `r`.
pub fn draw_tick(canvas: &mut Canvas, r: Rect, colour: u32) {
    draw_icon(canvas, r, TICK, Orient::Up, colour);
}

/// Slider position inside `well` for extent `e`.
pub fn slider(well: Rect, e: Extent, vertical: bool) -> Rect {
    let track = well.inset(2);
    let len = if vertical { track.h } else { track.w };
    let total = e.total.max(e.visible).max(1);
    let size = (len * e.visible / total).clamp(TOOL / 2, len);
    let start = (len - size) * e.offset / (total - e.visible).max(1);
    let start = start.clamp(0, len - size);
    if vertical {
        Rect::new(track.x, track.y + start, track.w, size)
    } else {
        Rect::new(track.x + start, track.y, size, track.h)
    }
}

/// Scroll offset that puts the slider's leading edge at `edge` (a y or x
/// coordinate); the inverse of [`slider`], clamped to the scrollable range.
pub fn offset_at(well: Rect, e: Extent, vertical: bool, edge: i32) -> i32 {
    let track = well.inset(2);
    let s = slider(well, e, vertical);
    let (start, len, size) = if vertical {
        (track.y, track.h, s.h)
    } else {
        (track.x, track.w, s.w)
    };
    let (room, scrollable) = (len - size, (e.total - e.visible).max(0));
    if room <= 0 || scrollable == 0 {
        return 0;
    }
    let moved = (edge - start).clamp(0, room);
    (moved * scrollable + room / 2) / room
}

fn draw_tool(canvas: &mut Canvas, r: Rect, icon: &[&str], orient: Orient) {
    canvas.frame(r, BLACK);
    canvas.fill(r.inset(1), GREY1);
    canvas.bevel(r.inset(1), WHITE, GREY4);
    draw_icon(canvas, r, icon, orient, BLACK);
}

fn draw_title(canvas: &mut Canvas, r: Rect, font: &Font, title: &str, focused: bool) {
    canvas.frame(r, BLACK);
    canvas.fill(r.inset(1), if focused { CREAM } else { GREY1 });
    canvas.bevel(r.inset(1), WHITE, GREY3);
    let max_chars = ((r.w - 8) / font.width).max(0) as usize;
    let shown = fit_title(title, max_chars);
    let x = r.x + (r.w - font.str_width(&shown)) / 2;
    let y = r.y + (r.h - font.height) / 2;
    font.draw_str(canvas, x, y, &shown, BLACK);
}

fn fit_title(title: &str, max_chars: usize) -> String {
    let n = title.chars().count();
    if n <= max_chars {
        return title.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    std::iter::once('…')
        .chain(title.chars().skip(n - keep))
        .take(max_chars)
        .collect()
}

fn draw_well(canvas: &mut Canvas, r: Rect, e: Extent, vertical: bool) {
    canvas.frame(r, BLACK);
    canvas.fill(r.inset(1), GREY3);
    let s = slider(r, e, vertical);
    canvas.fill(s, GREY1);
    canvas.bevel(s, WHITE, GREY4);
}

fn draw_icon(canvas: &mut Canvas, r: Rect, icon: &[&str], orient: Orient, ink: u32) {
    let (iw, ih) = (icon[0].len() as i32, icon.len() as i32);
    let (ow, oh) = match orient {
        Orient::Up | Orient::Down => (iw, ih),
        Orient::Left | Orient::Right => (ih, iw),
    };
    let (ox, oy) = (r.x + (r.w - ow) / 2, r.y + (r.h - oh) / 2);
    for (y, row) in icon.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            let colour = match ch {
                b'X' => ink,
                b'o' => WHITE,
                _ => continue,
            };
            let (x, y) = (x as i32, y as i32);
            let (dx, dy) = match orient {
                Orient::Up => (x, y),
                Orient::Down => (x, ih - 1 - y),
                Orient::Left => (y, x),
                Orient::Right => (ih - 1 - y, x),
            };
            canvas.put(ox + dx, oy + dy, colour);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_testing() {
        let l = Layout { w: 400, h: 300 };
        let cases = [
            ((5, 5), Some(Part::Back)),
            ((30, 5), Some(Part::Close)),
            ((200, 10), Some(Part::Title)),
            ((395, 5), Some(Part::Toggle)),
            ((390, 30), Some(Part::Up)),
            ((390, 150), Some(Part::VWell)),
            ((390, 270), Some(Part::Down)),
            ((390, 290), Some(Part::Resize)),
            ((5, 290), Some(Part::Left)),
            ((200, 290), Some(Part::HWell)),
            ((370, 290), Some(Part::Right)),
            ((200, 150), Some(Part::Work)),
            ((400, 150), None),
        ];
        for ((x, y), want) in cases {
            assert_eq!(l.hit(x, y), want, "({x},{y})");
        }
    }

    #[test]
    fn parts_share_borders() {
        let l = Layout { w: 400, h: 300 };
        let cases = [
            (Part::Back, Part::Close),
            (Part::Close, Part::Title),
            (Part::Title, Part::Toggle),
            (Part::Left, Part::HWell),
            (Part::HWell, Part::Right),
            (Part::Right, Part::Resize),
        ];
        for (a, b) in cases {
            assert_eq!(l.rect(a).right() - 1, l.rect(b).x, "{a:?}|{b:?}");
        }
        let column = [
            Part::Toggle,
            Part::Up,
            Part::VWell,
            Part::Down,
            Part::Resize,
        ];
        for pair in column.windows(2) {
            assert_eq!(
                l.rect(pair[0]).bottom() - 1,
                l.rect(pair[1]).y,
                "{:?}/{:?}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn slider_tracks_offset() {
        let well = Rect::new(0, 0, 22, 104);
        let cases = [
            (
                Extent {
                    total: 100,
                    visible: 50,
                    offset: 0,
                },
                Rect::new(2, 2, 18, 50),
            ),
            (
                Extent {
                    total: 100,
                    visible: 50,
                    offset: 50,
                },
                Rect::new(2, 52, 18, 50),
            ),
            (
                Extent {
                    total: 10,
                    visible: 50,
                    offset: 0,
                },
                Rect::new(2, 2, 18, 100),
            ),
            (
                Extent {
                    total: 10_000,
                    visible: 10,
                    offset: 0,
                },
                Rect::new(2, 2, 18, 11),
            ),
        ];
        for (e, want) in cases {
            assert_eq!(slider(well, e, true), want, "{e:?}");
        }
    }

    #[test]
    fn offset_at_inverts_slider() {
        let well = Rect::new(0, 0, 22, 104);
        let e = |offset| Extent {
            total: 100,
            visible: 50,
            offset,
        };
        for offset in [0, 1, 17, 25, 49, 50] {
            let s = slider(well, e(offset), true);
            assert_eq!(
                offset_at(well, e(0), true, s.y),
                offset,
                "slider at y={}",
                s.y
            );
        }
        let cases = [(-30, 0, "above the track"), (500, 50, "below the track")];
        for (edge, want, why) in cases {
            assert_eq!(offset_at(well, e(0), true, edge), want, "{why}");
        }
        assert_eq!(
            offset_at(
                well,
                Extent {
                    total: 10,
                    visible: 50,
                    offset: 0
                },
                true,
                40
            ),
            0,
            "nothing to scroll"
        );
    }

    #[test]
    fn titles_are_shortened_from_the_left() {
        let cases = [
            ("short", 10, "short"),
            ("/home/sascha/notes.txt", 10, "…notes.txt"),
            ("abc", 0, ""),
        ];
        for (title, max, want) in cases {
            assert_eq!(fit_title(title, max), want, "{title:?}");
        }
    }
}
