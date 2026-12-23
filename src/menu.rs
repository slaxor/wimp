// SPDX-License-Identifier: GPL-3.0-only
//! RISC OS menus: grey title bar, white entries, inverted highlight,
//! dotted separators, submenu arrows, ticks and shaded entries.

use crate::canvas::{Canvas, Rect};
use crate::font::Font;
use crate::furniture::{TOOL, draw_submenu_arrow, draw_tick};
use crate::palette::{BLACK, GREY2, GREY3, GREY4, WHITE};

const PAD: i32 = 12;
const ARROW_W: i32 = 18;
const SEP_H: i32 = 6;
const POINTER_OFFSET: i32 = 32;

/// One menu entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The text shown.
    pub label: String,
    /// Whether it shows a submenu arrow.
    pub submenu: bool,
    /// Whether a dividing line follows it.
    pub separator_after: bool,
    /// Whether it shows a tick.
    pub ticked: bool,
    /// Whether it is greyed out and cannot be chosen.
    pub shaded: bool,
    /// Key that runs the same command, shown right-aligned.
    pub shortcut: Option<String>,
}

impl Item {
    /// An entry that runs a command directly.
    pub fn leaf(label: &str) -> Self {
        Self {
            label: label.into(),
            submenu: false,
            separator_after: false,
            ticked: false,
            shaded: false,
            shortcut: None,
        }
    }

    /// An entry with a submenu arrow.
    pub fn sub(label: &str) -> Self {
        Self {
            submenu: true,
            ..Self::leaf(label)
        }
    }

    /// Marks this entry as the last of its group.
    pub fn then_separator(mut self) -> Self {
        self.separator_after = true;
        self
    }
}

/// A menu definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    /// Shown in the title bar.
    pub title: String,
    /// The entries, top to bottom.
    pub items: Vec<Item>,
}

/// A menu on screen with its geometry and the entry under the pointer.
#[derive(Clone, Debug)]
pub struct Open {
    /// What is shown.
    pub menu: Menu,
    /// The whole menu on screen, title bar included.
    pub frame: Rect,
    /// Each entry's area, in the order of `menu.items`.
    pub items: Vec<Rect>,
    /// The entry under the pointer.
    pub highlight: Option<usize>,
}

impl Open {
    /// Opens `menu` near the pointer the RISC OS way (left edge a little
    /// left of the pointer), kept inside `bounds`.
    pub fn new(menu: Menu, px: i32, py: i32, bounds: Rect, font: &Font) -> Self {
        Self::at(menu, px - POINTER_OFFSET, py - TOOL / 2, bounds, font)
    }

    /// Opens `menu` with its top-left corner at (`x`, `y`), kept inside `bounds`.
    pub fn at(menu: Menu, x: i32, y: i32, bounds: Rect, font: &Font) -> Self {
        let item_h = font.height + 4;
        let w = menu_width(&menu, font);
        let h = TOOL + menu.items.iter().map(|i| item_h + sep(i)).sum::<i32>() + 1;
        let x = x.clamp(bounds.x, (bounds.right() - w).max(bounds.x));
        let y = y.clamp(bounds.y, (bounds.bottom() - h).max(bounds.y));
        let items = item_rects(&menu, x + 1, y + TOOL, w - 2, item_h);
        Self {
            menu,
            frame: Rect::new(x, y, w, h),
            items,
            highlight: None,
        }
    }

    /// Moves the menu by (`dx`, `dy`).
    pub fn shift(&mut self, dx: i32, dy: i32) {
        self.frame.x += dx;
        self.frame.y += dy;
        for r in &mut self.items {
            r.x += dx;
            r.y += dy;
        }
    }

    /// Whether (`x`, `y`) is on the title bar.
    pub fn on_title(&self, x: i32, y: i32) -> bool {
        self.frame.contains(x, y) && y < self.frame.y + TOOL
    }

    /// The close box a torn-off menu shows at the right of its title bar.
    pub fn close_box(&self) -> Rect {
        let f = self.frame;
        Rect::new(f.right() - TOOL, f.y, TOOL, TOOL)
    }

    /// Draws the close box of a torn-off menu: a cross in a square.
    pub fn draw_close_box(&self, canvas: &mut Canvas) {
        let r = self.close_box();
        canvas.fill(r, GREY2);
        canvas.frame(r, BLACK);
        let inner = r.inset(r.w / 4);
        for d in 0..inner.w {
            canvas.fill(Rect::new(inner.x + d, inner.y + d, 2, 2), BLACK);
            canvas.fill(Rect::new(inner.right() - 2 - d, inner.y + d, 2, 2), BLACK);
        }
    }

    /// Index of the entry under (`x`, `y`).
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.items.iter().position(|r| r.contains(x, y))
    }

    /// Whether `x` lies over the submenu arrow area of entry `i`; moving
    /// there opens the submenu, as on RISC OS.
    pub fn in_arrow(&self, i: usize, x: i32) -> bool {
        self.items.get(i).is_some_and(|r| x >= r.right() - ARROW_W)
    }

    /// Draws the menu on top of whatever is below it.
    pub fn draw(&self, canvas: &mut Canvas, font: &Font) {
        let f = self.frame;
        canvas.fill(f, WHITE);
        canvas.fill(Rect::new(f.x, f.y, f.w, TOOL), GREY2);
        canvas.frame(f, BLACK);
        canvas.fill(Rect::new(f.x, f.y + TOOL - 1, f.w, 1), BLACK);
        font.draw_str(
            canvas,
            f.x + PAD,
            f.y + (TOOL - font.height) / 2,
            &self.menu.title,
            BLACK,
        );
        for (i, (item, r)) in self.menu.items.iter().zip(&self.items).enumerate() {
            self.draw_item(canvas, font, item, *r, self.highlight == Some(i));
        }
    }

    fn draw_item(&self, canvas: &mut Canvas, font: &Font, item: &Item, r: Rect, lit: bool) {
        let (bg, fg) = match (lit && !item.shaded, item.shaded) {
            (true, _) => (BLACK, WHITE),
            (false, true) => (WHITE, GREY3),
            (false, false) => (WHITE, BLACK),
        };
        canvas.fill(r, bg);
        font.draw_str(
            canvas,
            r.x + PAD - 1,
            r.y + (r.h - font.height) / 2,
            &item.label,
            fg,
        );
        if let Some(key) = &item.shortcut {
            let x = r.right() - ARROW_W - font.str_width(key);
            font.draw_str(canvas, x, r.y + (r.h - font.height) / 2, key, fg);
        }
        if item.ticked {
            draw_tick(canvas, Rect::new(r.x, r.y, PAD - 1, r.h), fg);
        }
        if item.submenu {
            draw_submenu_arrow(
                canvas,
                Rect::new(r.right() - ARROW_W, r.y, ARROW_W, r.h),
                fg,
            );
        }
        if item.separator_after {
            canvas.dashed_hline(r.x + 2, r.bottom() + SEP_H / 2, r.w - 4, 2, GREY4);
        }
    }
}

fn sep(item: &Item) -> i32 {
    if item.separator_after { SEP_H } else { 0 }
}

fn menu_width(menu: &Menu, font: &Font) -> i32 {
    let title = font.str_width(&menu.title) + 2 * PAD;
    let widest = |text: fn(&Item) -> Option<&str>| {
        menu.items
            .iter()
            .filter_map(text)
            .map(|t| font.str_width(t))
            .max()
            .unwrap_or(0)
    };
    let labels = widest(|i| Some(&i.label));
    let keys = widest(|i| i.shortcut.as_deref());
    let gap = if keys > 0 { 2 * font.width } else { 0 };
    title.max(labels + gap + keys + PAD + ARROW_W + 4) + 2
}

fn item_rects(menu: &Menu, x: i32, mut y: i32, w: i32, h: i32) -> Vec<Rect> {
    menu.items
        .iter()
        .map(|item| {
            let r = Rect::new(x, y, w, h);
            y += h + sep(item);
            r
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Menu {
        Menu {
            title: "Zap".into(),
            items: vec![
                Item::sub("File"),
                Item::leaf("Misc").then_separator(),
                Item::leaf("Quit"),
            ],
        }
    }

    #[test]
    fn hit_skips_separator_gap() {
        let font = Font::spleen();
        let m = Open::new(sample(), 100, 100, Rect::new(0, 0, 1000, 1000), &font);
        let (x, top) = (m.frame.x + 20, m.frame.y + TOOL);
        let cases = [
            (top - 5, None),
            (top + 1, Some(0)),
            (top + 21, Some(1)),
            (top + 40 + SEP_H / 2, None),
            (top + 40 + SEP_H + 1, Some(2)),
        ];
        for (y, want) in cases {
            assert_eq!(m.hit(x, y), want, "y offset {}", y - top);
        }
    }

    #[test]
    fn arrow_area_is_right_edge() {
        let font = Font::spleen();
        let m = Open::new(sample(), 100, 100, Rect::new(0, 0, 1000, 1000), &font);
        let r = m.items[0];
        let cases = [
            (r.x + 2, false),
            (r.right() - ARROW_W - 1, false),
            (r.right() - 2, true),
        ];
        for (x, want) in cases {
            assert_eq!(m.in_arrow(0, x), want, "x offset {}", x - r.x);
        }
        assert!(!m.in_arrow(9, r.right() - 2), "no such entry");
    }

    #[test]
    fn shifted_menus_hit_where_they_went() {
        let font = Font::spleen();
        let mut m = Open::new(sample(), 100, 100, Rect::new(0, 0, 1000, 1000), &font);
        let (x, y) = (m.items[2].x + 5, m.items[2].y + 5);
        m.shift(40, -20);
        let cases = [((x, y), None), ((x + 40, y - 20), Some(2))];
        for ((x, y), want) in cases {
            assert_eq!(m.hit(x, y), want, "({x},{y})");
        }
        let title = (m.frame.x + 5, m.frame.y + 2);
        assert!(m.on_title(title.0, title.1));
        assert!(!m.on_title(x + 40, y - 20), "entries are no title");
    }

    #[test]
    fn stays_inside_bounds() {
        let font = Font::spleen();
        let bounds = Rect::new(0, 0, 300, 200);
        let cases = [(10, 10), (290, 190), (150, 100)];
        for (px, py) in cases {
            let f = Open::new(sample(), px, py, bounds, &font).frame;
            assert_eq!(f.intersect(&bounds), f, "opened at ({px},{py})");
        }
    }
}
