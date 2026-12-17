// SPDX-License-Identifier: GPL-3.0-only
//! Resizing a window by dragging the resize icon ourselves, where the
//! platform cannot do it (`drag_resize_window` fails, e.g. on macOS).

use winit::dpi::{PhysicalPosition, PhysicalSize};

/// Smallest window, in logical pixels.
pub(super) const MIN_SIZE: (u32, u32) = (160, 120);

/// A resize drag that started with the pointer at `from` and the window
/// at `size`.
#[derive(Clone, Copy, Debug)]
pub(super) struct ResizeDrag {
    pub from: PhysicalPosition<f64>,
    pub size: PhysicalSize<u32>,
}

impl ResizeDrag {
    /// Window size with the pointer at `to`, no smaller than [`MIN_SIZE`]
    /// at `scale`.
    pub(super) fn size_at(&self, to: PhysicalPosition<f64>, scale: u32) -> PhysicalSize<u32> {
        let grow = |size: u32, delta: f64, min: u32| {
            let wanted = (f64::from(size) + delta).round().max(0.0) as u32;
            wanted.max(min * scale)
        };
        PhysicalSize::new(
            grow(self.size.width, to.x - self.from.x, MIN_SIZE.0),
            grow(self.size.height, to.y - self.from.y, MIN_SIZE.1),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_follows_the_pointer() {
        let drag = ResizeDrag {
            from: PhysicalPosition::new(630.0, 470.0),
            size: PhysicalSize::new(640, 480),
        };
        let cases = [
            ((630.0, 470.0), 1, (640, 480), "not moved"),
            ((700.5, 500.0), 1, (711, 510), "larger"),
            ((330.0, 270.0), 1, (340, 280), "smaller"),
            ((0.0, 0.0), 1, (160, 120), "clamped"),
            ((0.0, 0.0), 2, (320, 240), "clamped at scale 2"),
        ];
        for ((x, y), scale, (w, h), why) in cases {
            let got = drag.size_at(PhysicalPosition::new(x, y), scale);
            assert_eq!(got, PhysicalSize::new(w, h), "{why}");
        }
    }
}
