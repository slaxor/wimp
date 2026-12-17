// SPDX-License-Identifier: GPL-3.0-only
//! Software framebuffer and drawing primitives, pixels are `0x00RRGGBB`.
//!
//! Drawing happens in logical pixels; a canvas with scale `n` maps each
//! logical pixel to `n` x `n` device pixels. [`Canvas::put_device`] reaches
//! single device pixels for detail finer than a logical pixel, such as text.
//!
//! ```
//! use wimp::canvas::{Canvas, Rect};
//! use wimp::palette::{BLACK, GREY1, RED};
//!
//! let (w, h) = (40, 20);
//! let mut pixels = vec![0; (w * h) as usize];
//! let mut canvas = Canvas::new(&mut pixels, w, h);
//! canvas.fill(canvas.bounds(), GREY1);
//! canvas.frame(Rect::new(2, 2, 10, 6), BLACK);
//! canvas.put(5, 5, RED);
//! assert_eq!((pixels[0], pixels[2 * 40 + 2], pixels[5 * 40 + 5]), (GREY1, BLACK, RED));
//! ```
//!
//! At scale 2 the same drawing covers four times the device pixels:
//!
//! ```
//! use wimp::canvas::{Canvas, Rect};
//!
//! let mut pixels = vec![0; 8 * 8];
//! let mut canvas = Canvas::scaled(&mut pixels, 8, 8, 2);
//! assert_eq!(canvas.bounds(), Rect::new(0, 0, 4, 4));
//! canvas.put(0, 0, 0xFFFFFF);
//! assert_eq!(&pixels[..3], &[0xFFFFFF, 0xFFFFFF, 0]);
//! ```

/// Axis-aligned rectangle in pixels, `x`/`y` is the top-left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width; zero or less is empty.
    pub w: i32,
    /// Height; zero or less is empty.
    pub h: i32,
}

impl Rect {
    /// Creates a rectangle from its top-left corner and size.
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    /// Exclusive right edge.
    pub const fn right(&self) -> i32 {
        self.x + self.w
    }

    /// Exclusive bottom edge.
    pub const fn bottom(&self) -> i32 {
        self.y + self.h
    }

    /// Whether the point lies inside the rectangle.
    pub const fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    /// Shrinks the rectangle by `d` pixels on every side.
    pub const fn inset(&self, d: i32) -> Self {
        Self::new(self.x + d, self.y + d, self.w - 2 * d, self.h - 2 * d)
    }

    /// Whether the rectangle covers no pixel.
    pub const fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    /// Overlapping part of both rectangles, empty if they don't meet.
    pub fn intersect(&self, other: &Rect) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let w = (self.right().min(other.right()) - x).max(0);
        let h = (self.bottom().min(other.bottom()) - y).max(0);
        Self::new(x, y, w, h)
    }
}

/// Mutable view onto a row-major device pixel buffer; all drawing is clipped.
pub struct Canvas<'a> {
    px: &'a mut [u32],
    w: i32,
    h: i32,
    scale: i32,
}

impl<'a> Canvas<'a> {
    /// Wraps `px`, which must hold exactly `w * h` pixels, at scale 1.
    pub fn new(px: &'a mut [u32], w: u32, h: u32) -> Self {
        Self::scaled(px, w, h, 1)
    }

    /// Wraps `px` (`w` x `h` device pixels) with `scale` device pixels
    /// per logical pixel.
    pub fn scaled(px: &'a mut [u32], w: u32, h: u32, scale: u32) -> Self {
        assert_eq!(px.len(), (w * h) as usize, "canvas buffer size mismatch");
        assert!(scale > 0, "canvas scale must be positive");
        let (w, h, scale) = (w as i32, h as i32, scale as i32);
        Self { px, w, h, scale }
    }

    /// Device pixels per logical pixel.
    pub fn scale(&self) -> i32 {
        self.scale
    }

    /// The whole canvas as a rectangle in logical pixels.
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.w / self.scale, self.h / self.scale)
    }

    /// Sets one logical pixel, ignoring points outside the canvas.
    pub fn put(&mut self, x: i32, y: i32, c: u32) {
        self.fill(Rect::new(x, y, 1, 1), c);
    }

    /// Sets one device pixel, ignoring points outside the canvas.
    pub fn put_device(&mut self, x: i32, y: i32, c: u32) {
        if Rect::new(0, 0, self.w, self.h).contains(x, y) {
            self.px[(y * self.w + x) as usize] = c;
        }
    }

    /// Copies the rows of `src`, `w` device pixels wide, to device pixel
    /// position `x, y`, clipped to the canvas.
    pub fn blit_device(&mut self, x: i32, y: i32, w: i32, src: &[u32]) {
        if w <= 0 {
            return;
        }
        let h = src.len() as i32 / w;
        let r = Rect::new(x, y, w, h).intersect(&Rect::new(0, 0, self.w, self.h));
        if r.is_empty() {
            return;
        }
        for row in r.y..r.bottom() {
            let from = ((row - y) * w + r.x - x) as usize;
            let to = (row * self.w + r.x) as usize;
            self.px[to..to + r.w as usize].copy_from_slice(&src[from..from + r.w as usize]);
        }
    }

    /// Fills `r` (logical pixels) with colour `c`.
    pub fn fill(&mut self, r: Rect, c: u32) {
        let s = self.scale;
        let device = Rect::new(r.x * s, r.y * s, r.w * s, r.h * s);
        let r = device.intersect(&Rect::new(0, 0, self.w, self.h));
        if r.is_empty() {
            return;
        }
        for y in r.y..r.bottom() {
            let row = (y * self.w) as usize;
            self.px[row + r.x as usize..row + r.right() as usize].fill(c);
        }
    }

    /// Draws a 1px outline just inside `r`.
    pub fn frame(&mut self, r: Rect, c: u32) {
        self.bevel(r, c, c);
    }

    /// Draws a 1px outline, `light` on top/left and `dark` on bottom/right.
    pub fn bevel(&mut self, r: Rect, light: u32, dark: u32) {
        self.fill(Rect::new(r.x, r.y, r.w, 1), light);
        self.fill(Rect::new(r.x, r.y, 1, r.h), light);
        self.fill(Rect::new(r.x, r.bottom() - 1, r.w, 1), dark);
        self.fill(Rect::new(r.right() - 1, r.y, 1, r.h), dark);
    }

    /// Draws a dashed horizontal line, `on` pixels drawn then `on` skipped.
    pub fn dashed_hline(&mut self, x: i32, y: i32, len: i32, on: i32, c: u32) {
        for i in (0..len).filter(|i| (i / on) % 2 == 0) {
            self.put(x + i, y, c);
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn blit_device_clips() {
        let mut px = vec![0u32; 4 * 3];
        let mut c = Canvas::new(&mut px, 4, 3);
        let src = [1, 2, 3, 4, 5, 6];
        c.blit_device(-1, 1, 3, &src);
        c.blit_device(3, 2, 3, &src);
        assert_eq!(px, [0, 0, 0, 0, 2, 3, 0, 0, 5, 6, 0, 1]);
    }
    use super::*;

    #[test]
    fn rect_intersect() {
        let cases = [
            (
                Rect::new(0, 0, 10, 10),
                Rect::new(5, 5, 10, 10),
                Rect::new(5, 5, 5, 5),
            ),
            (
                Rect::new(0, 0, 10, 10),
                Rect::new(20, 20, 5, 5),
                Rect::new(20, 20, 0, 0),
            ),
            (
                Rect::new(-5, -5, 10, 10),
                Rect::new(0, 0, 4, 4),
                Rect::new(0, 0, 4, 4),
            ),
        ];
        for (a, b, want) in cases {
            assert_eq!(a.intersect(&b), want, "{a:?} & {b:?}");
        }
    }

    #[test]
    fn rect_contains() {
        let r = Rect::new(2, 2, 3, 3);
        let cases = [
            ((2, 2), true),
            ((4, 4), true),
            ((5, 4), false),
            ((1, 3), false),
        ];
        for ((x, y), want) in cases {
            assert_eq!(r.contains(x, y), want, "({x},{y})");
        }
    }

    #[test]
    fn drawing_beside_the_canvas_changes_nothing() {
        let outside = [
            Rect::new(5, 3, 2, 1),
            Rect::new(4, 0, 3, 4),
            Rect::new(0, 4, 4, 2),
            Rect::new(-3, 3, 2, 1),
        ];
        for r in outside {
            let mut px = vec![0u32; 4 * 4];
            Canvas::new(&mut px, 4, 4).fill(r, 1);
            assert_eq!(px, [0; 16], "fill {r:?}");
            Canvas::new(&mut px, 4, 4).blit_device(r.x, r.y, 2, &[1; 4]);
            assert_eq!(px, [0; 16], "blit at {r:?}");
        }
    }

    #[test]
    fn fill_is_clipped() {
        let mut px = vec![0u32; 16];
        Canvas::new(&mut px, 4, 4).fill(Rect::new(2, 2, 10, 10), 1);
        let want = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1];
        assert_eq!(px, want);
    }

    #[test]
    fn bevel_colours_edges() {
        let mut px = vec![0u32; 9];
        Canvas::new(&mut px, 3, 3).bevel(Rect::new(0, 0, 3, 3), 1, 2);
        assert_eq!(px, [1, 1, 2, 1, 0, 2, 2, 2, 2]);
    }

    #[test]
    fn scaled_drawing_covers_device_pixels() {
        let cases = [
            (
                Rect::new(0, 0, 1, 1),
                [1, 1, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            ),
            (
                Rect::new(1, 1, 5, 5),
                [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1],
            ),
        ];
        for (r, want) in cases {
            let mut px = vec![0u32; 16];
            Canvas::scaled(&mut px, 4, 4, 2).fill(r, 1);
            assert_eq!(px, want, "{r:?}");
        }
    }

    #[test]
    fn put_device_hits_single_pixel() {
        let mut px = vec![0u32; 16];
        let mut canvas = Canvas::scaled(&mut px, 4, 4, 2);
        canvas.put_device(3, 0, 1);
        canvas.put_device(4, 0, 1);
        assert_eq!(px, [0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn logical_bounds() {
        let mut px = vec![0u32; 35];
        assert_eq!(
            Canvas::scaled(&mut px, 7, 5, 2).bounds(),
            Rect::new(0, 0, 3, 2)
        );
    }
}
