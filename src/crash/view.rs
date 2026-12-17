// SPDX-License-Identifier: GPL-3.0-only
//! The window that shows a crash report and asks whether to send it.

use std::path::PathBuf;

use crate::app::{Action, View};
use crate::button;
use crate::canvas::{Canvas, Rect};
use crate::field::TextField;
use crate::font::Font;
use crate::frontend;
use crate::furniture::{self, Extent, Furniture, Layout, Part};
use crate::input::{Button, Input};
use crate::keymap::{Key, Stroke};
use crate::palette::{BLACK, GREY1, GREY4, RED, WHITE};
use crate::store;

const PAD: i32 = 8;
const SEND: &str = "Send";
const DISCARD: &str = "Don't send";
const COMMENT: &str = "What were you doing? (optional, sent with the report)";

/// One report in a window: the text, a line for a comment, Send and
/// Don't send.
pub(super) struct CrashView {
    file: PathBuf,
    lines: Vec<String>,
    font: Font,
    layout: Layout,
    top: usize,
    comment: TextField,
    status: Option<String>,
    focused: bool,
}

/// Where things are in the window.
struct Geometry {
    intro: Rect,
    text: Rect,
    label: Rect,
    field: Rect,
    send: Rect,
    discard: Rect,
}

impl CrashView {
    pub(super) fn new(file: PathBuf) -> CrashView {
        let lines = match store::read_to_string(&file) {
            Ok(text) => text.lines().map(|l| l.replace('\t', "    ")).collect(),
            Err(e) => vec![format!("{}: {e}", file.display())],
        };
        CrashView {
            file,
            lines,
            font: Font::spleen(),
            layout: Layout { w: 0, h: 0 },
            top: 0,
            comment: TextField::default(),
            status: None,
            focused: false,
        }
    }

    fn geometry(&self) -> Geometry {
        let inner = self.layout.work_inner().inset(PAD);
        let line = self.font.height;
        let (button_h, field_h) = (button::height(&self.font), line + 6);
        let send_w = button::width(&self.font, SEND);
        let discard_w = button::width(&self.font, DISCARD);
        let buttons_y = inner.bottom() - button_h;
        let send = Rect::new(inner.right() - send_w, buttons_y, send_w, button_h);
        let discard = Rect::new(send.x - PAD - discard_w, buttons_y, discard_w, button_h);
        let field = Rect::new(inner.x, buttons_y - PAD - field_h, inner.w, field_h);
        let label = Rect::new(inner.x, field.y - line - 2, inner.w, line);
        let intro = Rect::new(inner.x, inner.y, inner.w, 2 * line);
        let text_top = intro.bottom() + PAD / 2;
        let text = Rect::new(inner.x, text_top, inner.w, label.y - PAD - text_top);
        Geometry {
            intro,
            text,
            label,
            field,
            send,
            discard,
        }
    }

    fn rows(&self) -> usize {
        ((self.geometry().text.h - 4) / self.font.height).max(1) as usize
    }

    fn scroll(&mut self, by: i32) -> Action<CrashView> {
        let last = self.lines.len().saturating_sub(self.rows());
        self.top = self.top.saturating_add_signed(by as isize).min(last);
        Action::Redraw
    }

    fn send(&mut self) -> Action<CrashView> {
        match super::send(&self.file, self.comment.text()) {
            Ok(()) => Action::Close,
            Err(e) => {
                self.status = Some(format!("Not sent: {e}"));
                Action::Redraw
            }
        }
    }

    fn discard(&mut self) -> Action<CrashView> {
        if let Err(e) = super::discard(&self.file) {
            frontend::report(&format!("{}: {e}", self.file.display()));
        }
        Action::Close
    }

    fn press(&mut self, x: i32, y: i32, button: Button) -> Action<CrashView> {
        let g = self.geometry();
        if button != Button::Select {
            return Action::None;
        }
        if g.send.contains(x, y) {
            return self.send();
        }
        if g.discard.contains(x, y) {
            return self.discard();
        }
        if g.field.contains(x, y) {
            self.comment.click(x, g.field, &self.font);
            return Action::Redraw;
        }
        match self.layout.hit(x, y) {
            Some(Part::Back) => Action::Back,
            Some(Part::Close) => self.discard(),
            Some(Part::Title) => Action::Move,
            Some(Part::Toggle) => Action::ToggleSize,
            Some(Part::Resize) => Action::ResizeDrag,
            Some(Part::Up) => self.scroll(-1),
            Some(Part::Down) => self.scroll(1),
            _ => Action::None,
        }
    }

    fn key(&mut self, stroke: Stroke) -> Action<CrashView> {
        if self.comment.key(stroke) {
            return Action::Redraw;
        }
        let page = self.rows() as i32;
        match stroke.key {
            Key::Return => self.send(),
            Key::Escape => self.discard(),
            Key::Up => self.scroll(-1),
            Key::Down => self.scroll(1),
            Key::PageUp => self.scroll(-page),
            Key::PageDown => self.scroll(page),
            _ => Action::None,
        }
    }

    fn draw_text(&self, canvas: &mut Canvas, r: Rect) {
        canvas.fill(r, WHITE);
        canvas.bevel(r, GREY4, WHITE);
        let shown = self.lines.iter().skip(self.top).take(self.rows());
        for (i, line) in shown.enumerate() {
            let y = r.y + 2 + i as i32 * self.font.height;
            self.font.draw_str(canvas, r.x + 4, y, line, BLACK);
        }
    }
}

impl View for CrashView {
    fn handle(&mut self, input: Input) -> Action<CrashView> {
        match input {
            Input::Resize { w, h } => {
                self.layout = Layout { w, h };
                self.scroll(0)
            }
            Input::Press { x, y, button } => self.press(x, y, button),
            Input::Wheel(lines) => self.scroll(lines),
            Input::Char(c) => {
                self.comment.insert(c);
                Action::Redraw
            }
            Input::Key(stroke) => self.key(stroke),
            Input::Focus(focused) => {
                self.focused = focused;
                Action::Redraw
            }
            Input::CloseRequest => self.discard(),
            _ => Action::None,
        }
    }

    fn draw(&self, canvas: &mut Canvas) {
        let g = self.geometry();
        let font = &self.font;
        canvas.fill(self.layout.rect(Part::Work), GREY1);
        let intro = format!("{} stopped because of a bug.", super::app());
        font.draw_str(canvas, g.intro.x, g.intro.y, &intro, BLACK);
        let ask = "This report helps fixing it. Nothing is sent unless you choose Send.";
        font.draw_str(canvas, g.intro.x, g.intro.y + font.height, ask, BLACK);
        self.draw_text(canvas, g.text);
        font.draw_str(canvas, g.label.x, g.label.y, COMMENT, BLACK);
        self.comment.draw(canvas, g.field, font, self.focused);
        if let Some(status) = &self.status {
            font.draw_str(canvas, g.intro.x, g.send.y + 6, status, RED);
        }
        button::draw(canvas, g.discard, font, DISCARD, false);
        button::draw(canvas, g.send, font, SEND, true);
        let title = self.title();
        let window = Furniture {
            title: &title,
            focused: self.focused,
            vertical: Extent {
                total: self.lines.len().max(1) as i32,
                visible: self.rows() as i32,
                offset: self.top as i32,
            },
            horizontal: Extent::default(),
        };
        furniture::draw(canvas, &self.layout, font, &window);
    }

    fn title(&self) -> String {
        format!("{} crashed", super::app())
    }

    fn report(&mut self, message: String) {
        self.status = Some(message);
    }
}
