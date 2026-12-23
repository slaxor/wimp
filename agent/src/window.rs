// SPDX-License-Identifier: GPL-3.0-only
//! The agent's windows: a text and some buttons. Each runs as a program
//! of its own, `wimp-agent --ask` or `--show`.

use std::cell::Cell;
use std::error::Error;
use std::rc::Rc;
use std::time::{Duration, Instant};

use wimp::app::{Action, View};
use wimp::canvas::{Canvas, Rect};
use wimp::dialog::{Dialog, DialogEvent};
use wimp::font::Font;
use wimp::input::Input;
use wimp::palette::GREY1;

const SIZE: (u32, u32) = (640, 480);
/// A window that opens under a moving mouse or somebody typing takes no
/// answer from that.
const SETTLING: Duration = Duration::from_millis(700);

/// Shows `text` over `buttons`, the last of which closing the window and
/// Return take; which one was chosen.
pub fn choose(text: &str, buttons: &[&str]) -> Result<usize, Box<dyn Error>> {
    let last = buttons.len().saturating_sub(1);
    let chosen = Rc::new(Cell::new(last));
    let view = Choice {
        dialog: dialog(text, buttons),
        bounds: Rect::new(0, 0, 0, 0),
        font: Font::spleen(),
        opened: Instant::now(),
        chosen: Rc::clone(&chosen),
    };
    wimp::frontend::run("wimp-agent", SIZE, vec![view])?;
    Ok(chosen.get())
}

fn dialog(text: &str, buttons: &[&str]) -> Dialog<usize> {
    let dialog = Dialog::new("wimp-agent", text);
    let with_buttons = (0..).zip(buttons).fold(dialog, |d, (i, b)| d.button(b, i));
    with_buttons.default().cancel()
}

struct Choice {
    dialog: Dialog<usize>,
    bounds: Rect,
    font: Font,
    opened: Instant,
    chosen: Rc<Cell<usize>>,
}

impl View for Choice {
    fn handle(&mut self, input: Input) -> Action<Self> {
        match input {
            Input::Resize { w, h } => {
                self.bounds = Rect::new(0, 0, w, h);
                return Action::Redraw;
            }
            // Letters choose buttons, and are typed by accident.
            Input::Char(_) => return Action::None,
            Input::CloseRequest => {}
            _ if self.opened.elapsed() < SETTLING => return Action::None,
            _ => {}
        }
        match self.dialog.handle(input, self.bounds, &self.font) {
            DialogEvent::None if matches!(input, Input::Press { .. }) => Action::Move,
            DialogEvent::None => Action::None,
            DialogEvent::Redraw => Action::Redraw,
            DialogEvent::Chosen(button) => {
                self.chosen.set(button);
                Action::Close
            }
        }
    }

    fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(self.bounds, GREY1);
        self.dialog.draw(canvas, self.bounds, &self.font);
    }

    fn title(&self) -> String {
        "wimp-agent".into()
    }

    fn report(&mut self, message: String) {
        eprintln!("wimp-agent: {message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wimp::keymap::{Key, Stroke};

    const ALLOW: usize = 0;
    const DENY: usize = 1;

    fn choice(open_for: Duration) -> Choice {
        Choice {
            dialog: dialog("May it?", &["Allow", "Don't allow"]),
            bounds: Rect::new(0, 0, 640, 480),
            font: Font::spleen(),
            opened: Instant::now()
                .checked_sub(open_for)
                .expect("the clock runs that long"),
            chosen: Rc::new(Cell::new(DENY)),
        }
    }

    #[test]
    fn only_a_deliberate_answer_allows() {
        let key = |key| Input::Key(Stroke::plain(key));
        let (at_once, later) = (Duration::ZERO, SETTLING);
        let allow = vec![key(Key::Left), key(Key::Return)];
        let cases = [
            ("Allow, chosen", later, allow.clone(), Action::Close, ALLOW),
            ("Return", later, vec![key(Key::Return)], Action::Close, DENY),
            ("Escape", later, vec![key(Key::Escape)], Action::Close, DENY),
            (
                "closed",
                at_once,
                vec![Input::CloseRequest],
                Action::Close,
                DENY,
            ),
            ("typing", later, vec![Input::Char('a')], Action::None, DENY),
            ("too early", at_once, allow, Action::None, DENY),
        ];
        for (name, open_for, inputs, want, chosen) in cases {
            let mut view = choice(open_for);
            let last = inputs.into_iter().map(|i| view.handle(i)).last();
            assert_eq!(last, Some(want), "{name}");
            assert_eq!(view.chosen.get(), chosen, "{name}");
        }
    }
}
