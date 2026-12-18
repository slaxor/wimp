// SPDX-License-Identifier: GPL-3.0-only
//! Fingers as the three buttons and the wheel, for touch screens:
//!
//! | Gesture                          | Becomes                     |
//! |----------------------------------|-----------------------------|
//! | tap                              | Select click (two: double)  |
//! | one finger moves                 | Select drag                 |
//! | one finger held still, [`HOLD`]  | Menu click                  |
//! | two fingers tap                  | Adjust click                |
//! | two fingers move                 | the wheel                   |
//!
//! A finger that comes down is not a click yet: it waits to see which
//! gesture it starts. Positions are the window's physical pixels.

use std::collections::BTreeMap;

use web_time::{Duration, Instant};

use crate::input::Button;

/// How long a finger stays still for the menu.
pub const HOLD: Duration = Duration::from_millis(500);
/// How far a finger may wander and still be still, in pixels.
pub const SLOP: f64 = 12.0;
/// How far two fingers move for one line of the wheel, in pixels.
pub const LINE: f64 = 24.0;

/// What the fingers mean, as a mouse would have done it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointing {
    /// The pointer goes to `(x, y)`.
    Move(f64, f64),
    Press(Button),
    Release(Button),
    /// Lines, positive is down.
    Wheel(i32),
}

/// A finger touching, coming, moving or leaving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Moved,
    Up,
    /// The system took the finger away, for a gesture of its own.
    Cancelled,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Idle,
    /// One finger down at `start`, since `since`: which gesture is open.
    Waiting {
        finger: u64,
        start: (f64, f64),
        since: Instant,
    },
    /// One finger drags with Select pressed.
    Dragging { finger: u64 },
    /// Two fingers down; `y` their middle when the wheel last turned,
    /// `moved` whether it did.
    Two { at: (f64, f64), y: f64, moved: bool },
    /// The gesture is over; the fingers still down count no more.
    Done,
}

/// The fingers on one window.
#[derive(Debug, Default)]
pub struct Touches {
    fingers: BTreeMap<u64, (f64, f64)>,
    state: State,
}

impl Touches {
    /// Finger `finger` did `phase` at `(x, y)`, at `now`.
    pub fn touch(
        &mut self,
        finger: u64,
        phase: Phase,
        at: (f64, f64),
        now: Instant,
    ) -> Vec<Pointing> {
        match phase {
            Phase::Down | Phase::Moved => {
                self.fingers.insert(finger, at);
            }
            Phase::Up | Phase::Cancelled => {
                self.fingers.remove(&finger);
            }
        }
        let (state, out) = match (std::mem::take(&mut self.state), phase) {
            (State::Idle, Phase::Down) => (
                State::Waiting {
                    finger,
                    start: at,
                    since: now,
                },
                vec![Pointing::Move(at.0, at.1)],
            ),
            (State::Waiting { start, .. }, Phase::Down) => {
                let y = self.middle_y();
                (
                    State::Two {
                        at: start,
                        y,
                        moved: false,
                    },
                    Vec::new(),
                )
            }
            (
                waiting @ State::Waiting {
                    finger: f, start, ..
                },
                Phase::Moved,
            ) if f == finger => {
                if distance(start, at) <= SLOP {
                    (waiting, Vec::new())
                } else {
                    (
                        State::Dragging { finger },
                        vec![Pointing::Press(Button::Select), Pointing::Move(at.0, at.1)],
                    )
                }
            }
            (State::Waiting { finger: f, .. }, Phase::Up) if f == finger => (
                State::Idle,
                vec![
                    Pointing::Press(Button::Select),
                    Pointing::Release(Button::Select),
                ],
            ),
            (State::Waiting { finger: f, .. }, Phase::Cancelled) if f == finger => {
                (State::Idle, Vec::new())
            }
            (State::Dragging { finger: f }, Phase::Moved) if f == finger => (
                State::Dragging { finger: f },
                vec![Pointing::Move(at.0, at.1)],
            ),
            (State::Dragging { finger: f }, Phase::Up | Phase::Cancelled) if f == finger => {
                (self.after(), vec![Pointing::Release(Button::Select)])
            }
            (State::Two { at, y, moved }, Phase::Moved) => {
                let middle = self.middle_y();
                let lines = ((y - middle) / LINE).trunc();
                if lines == 0.0 {
                    (State::Two { at, y, moved }, Vec::new())
                } else {
                    let turned = State::Two {
                        at,
                        y: y - lines * LINE,
                        moved: true,
                    };
                    (turned, vec![Pointing::Wheel(lines as i32)])
                }
            }
            (
                State::Two {
                    at, moved: false, ..
                },
                Phase::Up,
            ) => (
                self.after(),
                vec![
                    Pointing::Move(at.0, at.1),
                    Pointing::Press(Button::Adjust),
                    Pointing::Release(Button::Adjust),
                ],
            ),
            (State::Two { .. }, Phase::Up | Phase::Cancelled) => (self.after(), Vec::new()),
            (State::Done, _) => (self.after(), Vec::new()),
            (state, _) => (state, Vec::new()),
        };
        self.state = state;
        out
    }

    /// What holding still did by `now`: the menu, once.
    pub fn tick(&mut self, now: Instant) -> Vec<Pointing> {
        match self.state {
            State::Waiting { since, .. } if now >= since + HOLD => {
                self.state = State::Done;
                vec![
                    Pointing::Press(Button::Menu),
                    Pointing::Release(Button::Menu),
                ]
            }
            _ => Vec::new(),
        }
    }

    /// When [`Touches::tick`] has something to say.
    pub fn deadline(&self) -> Option<Instant> {
        match self.state {
            State::Waiting { since, .. } => Some(since + HOLD),
            _ => None,
        }
    }

    /// Idle once no finger is down, else waiting for that.
    fn after(&self) -> State {
        if self.fingers.is_empty() {
            State::Idle
        } else {
            State::Done
        }
    }

    fn middle_y(&self) -> f64 {
        let ys: Vec<f64> = self.fingers.values().map(|&(_, y)| y).collect();
        ys.iter().sum::<f64>() / ys.len().max(1) as f64
    }
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    use Phase::{Cancelled, Down, Moved, Up};
    use Pointing::{Move, Press, Release, Wheel};

    const SELECT: Button = Button::Select;
    const MENU: Button = Button::Menu;
    const ADJUST: Button = Button::Adjust;

    /// One step: after `ms` milliseconds, finger `finger` does `phase` at
    /// `(x, y)`; `None` for a tick.
    type Step = (u64, Option<(u64, Phase, f64, f64)>);

    fn run(steps: &[Step]) -> Vec<Pointing> {
        let start = Instant::now();
        let mut touches = Touches::default();
        let mut out = Vec::new();
        for &(ms, step) in steps {
            let now = start + Duration::from_millis(ms);
            match step {
                Some((finger, phase, x, y)) => {
                    out.extend(touches.touch(finger, phase, (x, y), now))
                }
                None => out.extend(touches.tick(now)),
            }
        }
        out
    }

    #[test]
    fn gestures_become_buttons_and_the_wheel() {
        let cases: [(&str, &[Step], Vec<Pointing>); 8] = [
            (
                "tap",
                &[
                    (0, Some((1, Down, 10.0, 20.0))),
                    (80, Some((1, Up, 10.0, 20.0))),
                ],
                vec![Move(10.0, 20.0), Press(SELECT), Release(SELECT)],
            ),
            (
                "tap with a wobble",
                &[
                    (0, Some((1, Down, 10.0, 20.0))),
                    (40, Some((1, Moved, 15.0, 24.0))),
                    (80, Some((1, Up, 15.0, 24.0))),
                ],
                vec![Move(10.0, 20.0), Press(SELECT), Release(SELECT)],
            ),
            (
                "drag",
                &[
                    (0, Some((1, Down, 10.0, 20.0))),
                    (40, Some((1, Moved, 40.0, 20.0))),
                    (60, Some((1, Moved, 60.0, 30.0))),
                    (80, Some((1, Up, 60.0, 30.0))),
                ],
                vec![
                    Move(10.0, 20.0),
                    Press(SELECT),
                    Move(40.0, 20.0),
                    Move(60.0, 30.0),
                    Release(SELECT),
                ],
            ),
            (
                "hold",
                &[
                    (0, Some((1, Down, 10.0, 20.0))),
                    (300, None),
                    (520, None),
                    (600, None),
                    (700, Some((1, Up, 10.0, 20.0))),
                ],
                vec![Move(10.0, 20.0), Press(MENU), Release(MENU)],
            ),
            (
                "two fingers tap",
                &[
                    (0, Some((1, Down, 10.0, 20.0))),
                    (20, Some((2, Down, 50.0, 20.0))),
                    (90, Some((1, Up, 10.0, 20.0))),
                    (95, Some((2, Up, 50.0, 20.0))),
                ],
                vec![
                    Move(10.0, 20.0),
                    Move(10.0, 20.0),
                    Press(ADJUST),
                    Release(ADJUST),
                ],
            ),
            (
                "two fingers move up: down by two lines",
                &[
                    (0, Some((1, Down, 10.0, 200.0))),
                    (20, Some((2, Down, 50.0, 200.0))),
                    (60, Some((1, Moved, 10.0, 150.0))),
                    (61, Some((2, Moved, 50.0, 150.0))),
                    (90, Some((1, Up, 10.0, 150.0))),
                    (95, Some((2, Up, 50.0, 150.0))),
                ],
                vec![Move(10.0, 200.0), Wheel(1), Wheel(1)],
            ),
            (
                "a cancelled finger clicks nothing",
                &[
                    (0, Some((1, Down, 10.0, 20.0))),
                    (80, Some((1, Cancelled, 10.0, 20.0))),
                ],
                vec![Move(10.0, 20.0)],
            ),
            (
                "after the menu the finger counts no more",
                &[
                    (0, Some((1, Down, 10.0, 20.0))),
                    (600, None),
                    (650, Some((1, Moved, 90.0, 90.0))),
                    (700, Some((1, Up, 90.0, 90.0))),
                    (800, Some((1, Down, 30.0, 30.0))),
                    (850, Some((1, Up, 30.0, 30.0))),
                ],
                vec![
                    Move(10.0, 20.0),
                    Press(MENU),
                    Release(MENU),
                    Move(30.0, 30.0),
                    Press(SELECT),
                    Release(SELECT),
                ],
            ),
        ];
        for (name, steps, want) in cases {
            assert_eq!(run(steps), want, "{name}");
        }
    }

    #[test]
    fn only_a_waiting_finger_has_a_deadline() {
        let now = Instant::now();
        let mut touches = Touches::default();
        assert_eq!(touches.deadline(), None);
        touches.touch(1, Down, (0.0, 0.0), now);
        assert_eq!(touches.deadline(), Some(now + HOLD));
        touches.touch(1, Moved, (50.0, 0.0), now);
        assert_eq!(touches.deadline(), None, "dragging");
    }
}
