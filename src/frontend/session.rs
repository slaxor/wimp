//! The windows kept across page reloads, where the platform keeps them
//! (the browser's local storage): where each window was and what its
//! view needs to come back ([`crate::app::View::snapshot`]). One text per
//! application: per window a line `x y w h z length`, position and size
//! in logical pixels and the place in the stack, then `length`
//! characters U+0000 to U+00FF, one per byte of the snapshot.

use web_time::{Duration, Instant};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::window::Window;

use super::{platform, report};
use crate::store;

/// How long after a change the windows are written down: what a reload
/// or a crash can lose at most.
pub(super) const DELAY: Duration = Duration::from_secs(1);

/// Where a window was on the page, in logical pixels, and how far up
/// the stack of all applications' windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub z: i32,
}

impl Place {
    /// Where `window` is now; None where the platform cannot tell.
    pub fn of(window: &Window) -> Option<Place> {
        let factor = window.scale_factor();
        let at: LogicalPosition<i32> = window.outer_position().ok()?.to_logical(factor);
        let size: LogicalSize<u32> = window.inner_size().to_logical(factor);
        Some(Place {
            x: at.x,
            y: at.y,
            w: size.width,
            h: size.height,
            z: platform::stacking(window).unwrap_or(0),
        })
    }
}

/// One window as kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Kept {
    pub place: Place,
    pub snapshot: Vec<u8>,
}

/// The kept windows of one application, written a [`DELAY`] after
/// something changed.
pub(super) struct Session {
    key: String,
    written: String,
    /// When the windows are due to be written down, if they changed.
    pub due: Option<Instant>,
}

impl Session {
    /// The session of `app`, and the windows it kept last time.
    pub fn load(app: &str) -> (Session, Vec<Kept>) {
        let key = format!("wimp:session:{app}");
        let written = platform::load_session(&key).unwrap_or_default();
        let kept = decode(&written).unwrap_or_else(|| {
            report(&format!("{app}: the windows kept last time are unreadable"));
            Vec::new()
        });
        let session = Session {
            key,
            written,
            due: None,
        };
        (session, kept)
    }

    /// Notes a change: the windows are written down a [`DELAY`] from
    /// the first change since they were last. When that is.
    pub fn touch(&mut self) -> Instant {
        *self.due.get_or_insert_with(|| Instant::now() + DELAY)
    }

    /// Writes `kept` down, if it differs from what was written last.
    pub fn save(&mut self, kept: &[Kept]) {
        self.due = None;
        let text = encode(kept);
        if text != self.written {
            platform::save_session(&self.key, &text);
            self.written = text;
        }
    }
}

fn encode(kept: &[Kept]) -> String {
    kept.iter()
        .map(|k| {
            let Place { x, y, w, h, z } = k.place;
            let len = k.snapshot.len();
            format!(
                "{x} {y} {w} {h} {z} {len}\n{}",
                store::as_chars(&k.snapshot)
            )
        })
        .collect()
}

fn decode(text: &str) -> Option<Vec<Kept>> {
    let mut kept = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (line, after) = rest.split_once('\n')?;
        let (place, len) = header(line)?;
        let end = after
            .char_indices()
            .nth(len)
            .map_or(after.len(), |(i, _)| i);
        let snapshot = store::from_chars(&after[..end])?;
        if snapshot.len() != len {
            return None;
        }
        kept.push(Kept { place, snapshot });
        rest = &after[end..];
    }
    Some(kept)
}

fn header(line: &str) -> Option<(Place, usize)> {
    let fields: Vec<&str> = line.split(' ').collect();
    let [x, y, w, h, z, len] = fields.as_slice() else {
        return None;
    };
    let place = Place {
        x: x.parse().ok()?,
        y: y.parse().ok()?,
        w: w.parse().ok()?,
        h: h.parse().ok()?,
        z: z.parse().ok()?,
    };
    Some((place, len.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(x: i32, snapshot: &[u8]) -> Kept {
        Kept {
            place: Place {
                x,
                y: 40,
                w: 640,
                h: 480,
                z: -3,
            },
            snapshot: snapshot.to_vec(),
        }
    }

    #[test]
    fn windows_come_back_as_kept() {
        let cases = [
            vec![],
            vec![kept(8, b"")],
            vec![kept(-20, b"\x00\xff\n12 3 4 5 6\n")],
            vec![kept(8, b"first"), kept(32, b"second\n")],
        ];
        for want in cases {
            assert_eq!(decode(&encode(&want)), Some(want.clone()), "{want:?}");
        }
    }

    #[test]
    fn damaged_texts_are_none() {
        let cases = [
            "8 40 640 480 1 5",
            "8 40 640 480 1 9\nshort",
            "8 40 640 480 5\nhello",
            "8 40 -640 480 1 5\nhello",
            "8 40 640 480 1 1\n\u{100}",
        ];
        for text in cases {
            assert_eq!(decode(text), None, "{text:?}");
        }
    }
}
