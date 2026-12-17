// SPDX-License-Identifier: GPL-3.0-only
//! A tour of wimp: one kind of window that uses every part of the
//! toolkit. The window holds a few lines of text: type into the field
//! and press Return to add one, open and save them as files, copy and
//! paste, pick the ink from a menu built at run time. Closing with
//! unsaved lines asks first; in the browser the windows come back after
//! a reload, unsaved lines included.
//!
//!   cargo run --example demo --features winit
//!   scripts/web.sh --example demo     (the browser version)
//!
//! Keys and menus are bundled below; a `keys` or `menus` file in
//! `~/.config/wimp-demo` replaces them. Demo > Crash panics on purpose,
//! to show the crash report window. Reports go where the CRASH_REPORTS_*
//! variables said at build time (see `wimp::crash_destination!`);
//! without them to a made-up server, so sending fails.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::cell::RefCell;
use std::error::Error;
use std::path::PathBuf;
use std::rc::Rc;

use wimp::app::{Action, View};
use wimp::canvas::{Canvas, Rect};
use wimp::clipboard::Clipboard;
use wimp::command::Call;
use wimp::crash::{self, Destination};
use wimp::dialog::{Dialog, DialogEvent};
use wimp::field::TextField;
use wimp::filepicker::{FilePicker, PickEvent};
use wimp::font::Font;
use wimp::frontend;
use wimp::furniture::{self, Extent, Furniture, Layout, Part};
use wimp::input::{Button, Input};
use wimp::keymap::{Key, Keymap, Stroke};
use wimp::menus::{Entry, MenuDef, MenuSet};
use wimp::palette::{BLACK, GREY1, GREY4, WHITE, WIMP};
use wimp::popups::{MenuContext, MenuEvent, MenuHost, Popups};
use wimp::snapshot::Document;
use wimp::store;

const APP: &str = "wimp-demo";
const WINDOW_SIZE: (u32, u32) = (560, 420);
const TEXT_FILETYPE: u16 = 0xfff;
const PAD: i32 = 6;

/// Where crash reports go: as built, or else a made-up bucket, so that
/// the window still shows.
const CRASH_REPORTS: Option<Destination> = match wimp::crash_destination!() {
    Some(destination) => Some(destination),
    None => Destination::from_build(
        Some("https://objs.example.org"),
        Some("crashes"),
        Some("GKexample"),
        Some("secret"),
    ),
};
const SWATCH: i32 = 24;

const KEYS: &str = "\
| key     command
F3        SAVE
sF3       SAVEAS
cO        OPEN
cC        COPY
cV        PASTE
cN        NEWWINDOW
cQ        CLOSE
Return    ADDLINE
Up        SCROLL -1
Down      SCROLL 1
PageUp    SCROLL -10
PageDown  SCROLL 10
";

const MENUS: &str = "\
.Demo \"Demo\"
    \"File\"          > .File
    \"Edit\"          > .Edit
    \"Ink\"           > INKS
    \"Palette\"       PALETTE
    -
    \"New window\"    NEWWINDOW
    \"Close\"         CLOSE
    \"Crash\"         CRASH
.File \"File\"
    \"Open...\"       OPEN
    \"Save\"          SAVE
    \"Save as...\"    SAVEAS
.Edit \"Edit\"
    \"Add line\"      ADDLINE
    \"Copy field\"    COPY
    \"Paste lines\"   PASTE
    \"Clear\"         CLEAR
";

/// Every command: name and the help shown while the pointer is on its
/// menu entry.
const COMMANDS: [(&str, &str); 13] = [
    ("ADDLINE", "Add the field's text as a line"),
    ("CLEAR", "Remove all lines"),
    ("CLOSE", "Close this window, asking if lines would be lost"),
    ("COPY", "Copy the field's text to the clipboard"),
    ("CRASH", "Panic, to show the crash report window"),
    ("INK", "Draw the lines in this Wimp colour"),
    ("NEWWINDOW", "Open another demo window"),
    ("OPEN", "Load a text file into a new window"),
    ("PALETTE", "Show or hide the Wimp palette"),
    ("PASTE", "Add the clipboard's text as lines"),
    ("SAVE", "Save the lines to their file"),
    ("SAVEAS", "Save the lines under a new name"),
    ("SCROLL", "Scroll by a number of lines"),
];

/// The Wimp colours by number, for the ink menu.
const COLOUR_NAMES: [&str; 16] = [
    "White",
    "Grey 1",
    "Grey 2",
    "Grey 3",
    "Grey 4",
    "Grey 5",
    "Grey 6",
    "Black",
    "Dark blue",
    "Yellow",
    "Green",
    "Red",
    "Cream",
    "Army green",
    "Orange",
    "Light blue",
];

/// What all windows share.
struct Kit {
    font: Font,
    keys: Keymap,
    menus: MenuSet,
    clipboard: Rc<RefCell<dyn Clipboard>>,
}

/// The answers of the box that asks before closing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closing {
    Discard,
    Cancel,
    Save,
}

/// What the file picker is open for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Open,
    Save,
    SaveAndClose,
}

/// One demo window.
struct Demo {
    kit: Rc<Kit>,
    layout: Layout,
    lines: Vec<String>,
    path: Option<PathBuf>,
    modified: bool,
    top: usize,
    ink: usize,
    palette: bool,
    focused: bool,
    field: TextField,
    message: Option<String>,
    popups: Popups,
    picker: Option<(FilePicker, Purpose)>,
    asking: Option<Dialog<Closing>>,
}

fn main() -> Result<(), Box<dyn Error>> {
    crash::init(APP, env!("CARGO_PKG_VERSION"), CRASH_REPORTS);
    let keys = frontend::read_config(APP, "keys", KEYS)?;
    let menus = frontend::read_config(APP, "menus", MENUS)?;
    let kit = Rc::new(Kit {
        font: Font::spleen(),
        keys: Keymap::parse(&keys)?,
        menus: MenuSet::parse(&menus, &[])?,
        clipboard: frontend::system_clipboard(),
    });
    let fresh = vec![Demo::new(Rc::clone(&kit))];
    frontend::run_restoring(APP, WINDOW_SIZE, fresh, move |bytes| {
        Demo::restore(bytes, Rc::clone(&kit))
    })
}

impl Demo {
    fn new(kit: Rc<Kit>) -> Demo {
        Demo {
            kit,
            layout: Layout { w: 0, h: 0 },
            lines: vec![
                "Type into the field, Return adds the line.".into(),
                "Menu (middle button) for everything else.".into(),
            ],
            path: None,
            modified: false,
            top: 0,
            ink: 7,
            palette: true,
            focused: false,
            field: TextField::default(),
            message: None,
            popups: Popups::default(),
            picker: None,
            asking: None,
        }
    }

    fn open(path: PathBuf, kit: Rc<Kit>) -> std::io::Result<Demo> {
        let text = store::read_to_string(&path)?;
        Ok(Demo {
            lines: text.lines().map(String::from).collect(),
            path: Some(path),
            ..Demo::new(kit)
        })
    }

    /// The window as [`View::snapshot`] kept it.
    fn restore(bytes: &[u8], kit: Rc<Kit>) -> Option<Demo> {
        let kept = Document::parse(bytes)?;
        let text = String::from_utf8(kept.bytes).ok()?;
        Some(Demo {
            lines: text.lines().map(String::from).collect(),
            path: kept.path,
            modified: kept.modified,
            ..Demo::new(kit)
        })
    }

    /// Still as it opened: a file opened from here takes its place.
    fn untouched(&self) -> bool {
        self.path.is_none() && !self.modified
    }

    fn text(&self) -> String {
        let mut text = self.lines.join("\n");
        text.push('\n');
        text
    }

    fn window(&self) -> Rect {
        Rect::new(0, 0, self.layout.w, self.layout.h)
    }

    fn say(&mut self, message: impl Into<String>) -> Action<Demo> {
        self.message = Some(message.into());
        Action::Redraw
    }

    /// Input goes to whatever is on top: the box, the picker, the
    /// menus, then the window itself.
    fn dispatch(&mut self, input: Input) -> Action<Demo> {
        if self.asking.is_some() {
            return self.answer(input);
        }
        if self.picker.is_some() {
            return self.pick(input);
        }
        match input {
            Input::Resize { w, h } => {
                self.layout = Layout { w, h };
                self.scroll(0)
            }
            Input::CloseRequest => self.close(),
            Input::Press { x, y, button } => self.press(x, y, button),
            Input::Motion { x, y } if self.popups.is_open() => {
                self.with_menus(|popups, ctx| popups.motion(x, y, ctx))
            }
            Input::Wheel(lines) => self.scroll(lines),
            Input::Char(c) => {
                self.field.insert(c);
                Action::Redraw
            }
            Input::Key(stroke) => self.key(stroke),
            Input::Focus(focused) => {
                self.focused = focused;
                Action::Redraw
            }
            _ => Action::None,
        }
    }

    fn key(&mut self, stroke: Stroke) -> Action<Demo> {
        if self.popups.is_open() && stroke == Stroke::plain(Key::Escape) {
            self.popups.close();
            return Action::Redraw;
        }
        if self.field.key(stroke) {
            return Action::Redraw;
        }
        match self.kit.keys.get(&stroke).map(<[Call]>::to_vec) {
            Some(calls) => self.run(&calls),
            None => self.say(format!("{} does nothing here", stroke.label())),
        }
    }

    fn press(&mut self, x: i32, y: i32, button: Button) -> Action<Demo> {
        if self.popups.is_open() {
            return self.with_menus(|popups, ctx| popups.press(x, y, button, ctx));
        }
        if button == Button::Menu {
            return self.with_menus(|popups, ctx| popups.open("Demo", x, y, ctx));
        }
        match self.layout.hit(x, y) {
            Some(Part::Back) => Action::Back,
            Some(Part::Close) => self.close(),
            Some(Part::Title) => Action::Move,
            Some(Part::Toggle) => Action::ToggleSize,
            Some(Part::Resize) => Action::ResizeDrag,
            Some(Part::Up) => self.scroll(-1),
            Some(Part::Down) => self.scroll(1),
            Some(Part::VWell) => self.page(y),
            Some(Part::Work) => self.click(x, y),
            _ => Action::None,
        }
    }

    fn click(&mut self, x: i32, y: i32) -> Action<Demo> {
        let field = self.field_rect();
        if field.contains(x, y) {
            self.field.click(x, field, &self.kit.font);
            return Action::Redraw;
        }
        match self.swatch_at(x, y) {
            Some(colour) => self.run(&[Call::new("INK").with(colour as i64)]),
            None => Action::None,
        }
    }

    /// Runs the popups with a menu context, then acts on what they report.
    fn with_menus(
        &mut self,
        act: impl FnOnce(&mut Popups, &MenuContext) -> MenuEvent,
    ) -> Action<Demo> {
        let mut popups = std::mem::take(&mut self.popups);
        let kit = Rc::clone(&self.kit);
        let event = act(&mut popups, &self.menu_context(&kit));
        let action = match event {
            MenuEvent::None => Action::None,
            MenuEvent::Redraw => Action::Redraw,
            MenuEvent::Run { calls, keep_open } => {
                let action = Action::Redraw.and(self.run(&calls));
                if keep_open {
                    popups.refresh(&self.menu_context(&kit));
                }
                action
            }
        };
        self.popups = popups;
        action
    }

    fn menu_context<'a>(&'a self, kit: &'a Kit) -> MenuContext<'a> {
        MenuContext {
            menus: &kit.menus,
            host: self,
            font: &kit.font,
            bounds: self.window(),
        }
    }

    fn run(&mut self, calls: &[Call]) -> Action<Demo> {
        calls
            .iter()
            .fold(Action::None, |action, call| action.and(self.call(call)))
    }

    fn call(&mut self, call: &Call) -> Action<Demo> {
        match call.name.as_str() {
            "ADDLINE" => self.add_line(),
            "CLEAR" => self.edit(Vec::new()),
            "CLOSE" => self.close(),
            "COPY" => self.copy(),
            "CRASH" => panic!("the demo crashed on purpose"),
            "INK" => self.set_ink(call.int()),
            "NEWWINDOW" => Action::Open(Box::new(Demo::new(Rc::clone(&self.kit)))),
            "OPEN" => self.pick_file(FilePicker::open(self.path.as_deref()), Purpose::Open),
            "PALETTE" => {
                self.palette = !self.palette;
                Action::Redraw
            }
            "PASTE" => self.paste(),
            "SAVE" => self.save(Purpose::Save),
            "SAVEAS" => self.save_as(Purpose::Save),
            "SCROLL" => self.scroll(call.int().unwrap_or(1) as i32),
            other => self.say(format!("{other} is not a demo command")),
        }
    }

    fn add_line(&mut self) -> Action<Demo> {
        if self.field.is_empty() {
            return self.say("Type something into the field first");
        }
        let mut lines = std::mem::take(&mut self.lines);
        lines.push(self.field.text().into());
        self.field.set("");
        self.edit(lines)
    }

    fn edit(&mut self, lines: Vec<String>) -> Action<Demo> {
        self.lines = lines;
        self.modified = true;
        self.scroll(0)
    }

    fn copy(&mut self) -> Action<Demo> {
        self.kit
            .clipboard
            .borrow_mut()
            .set(self.field.text().into());
        self.say("Copied the field")
    }

    fn paste(&mut self) -> Action<Demo> {
        let Some(text) = self.kit.clipboard.borrow_mut().get() else {
            return self.say("The clipboard is empty");
        };
        let mut lines = std::mem::take(&mut self.lines);
        lines.extend(text.lines().map(String::from));
        self.edit(lines)
    }

    fn set_ink(&mut self, colour: Option<i64>) -> Action<Demo> {
        match colour.and_then(|c| usize::try_from(c).ok()) {
            Some(c) if c < WIMP.len() => {
                self.ink = c;
                Action::Redraw
            }
            _ => self.say("Inks are Wimp colours 0 to 15"),
        }
    }

    fn scroll(&mut self, by: i32) -> Action<Demo> {
        let last = self.lines.len().saturating_sub(self.rows());
        self.top = self.top.saturating_add_signed(by as isize).min(last);
        Action::Redraw
    }

    /// A click in the scroll well pages towards it.
    fn page(&mut self, y: i32) -> Action<Demo> {
        let well = self.layout.rect(Part::VWell);
        let slider = furniture::slider(well, self.extent(), true);
        let rows = self.rows() as i32;
        self.scroll(if y < slider.y { -rows } else { rows })
    }

    fn save(&mut self, purpose: Purpose) -> Action<Demo> {
        let Some(path) = self.path.clone() else {
            return self.save_as(purpose);
        };
        if let Err(e) = store::write(&path, self.text()) {
            return self.say(format!("{}: {e}", path.display()));
        }
        self.modified = false;
        match purpose {
            Purpose::SaveAndClose => Action::Close,
            _ => self.say(format!("Saved {}", path.display())),
        }
    }

    fn save_as(&mut self, purpose: Purpose) -> Action<Demo> {
        let picker = FilePicker::save(self.path.as_deref()).typed(TEXT_FILETYPE, "Lines");
        self.pick_file(picker, purpose)
    }

    fn pick_file(&mut self, picker: FilePicker, purpose: Purpose) -> Action<Demo> {
        self.popups.close();
        self.picker = Some((picker, purpose));
        Action::Redraw
    }

    fn pick(&mut self, input: Input) -> Action<Demo> {
        let window = self.window();
        let Some((picker, purpose)) = &mut self.picker else {
            return Action::None;
        };
        let purpose = *purpose;
        match picker.handle(input, window, &self.kit.font) {
            PickEvent::None => Action::None,
            PickEvent::Redraw => Action::Redraw,
            PickEvent::Cancelled => {
                self.picker = None;
                Action::Redraw
            }
            PickEvent::Chosen(path) => {
                self.picker = None;
                Action::Redraw.and(self.picked(path, purpose))
            }
        }
    }

    fn picked(&mut self, path: PathBuf, purpose: Purpose) -> Action<Demo> {
        if purpose != Purpose::Open {
            self.path = Some(path);
            return self.save(purpose);
        }
        match Demo::open(path.clone(), Rc::clone(&self.kit)) {
            Ok(demo) if self.untouched() => Action::Replace(Box::new(demo)),
            Ok(demo) => Action::Open(Box::new(demo)),
            Err(e) => self.say(format!("{}: {e}", path.display())),
        }
    }

    fn close(&mut self) -> Action<Demo> {
        if !self.modified {
            return Action::Close;
        }
        let name = self.title();
        self.popups.close();
        self.asking = Some(
            Dialog::new(&name, "Save the lines before closing?")
                .button("Discard", Closing::Discard)
                .button("Cancel", Closing::Cancel)
                .cancel()
                .button("Save", Closing::Save)
                .default(),
        );
        Action::Redraw
    }

    fn answer(&mut self, input: Input) -> Action<Demo> {
        let window = self.window();
        let Some(dialog) = &mut self.asking else {
            return Action::None;
        };
        match dialog.handle(input, window, &self.kit.font) {
            DialogEvent::None => Action::None,
            DialogEvent::Redraw => Action::Redraw,
            DialogEvent::Chosen(answer) => {
                self.asking = None;
                match answer {
                    Closing::Discard => Action::Close,
                    Closing::Cancel => Action::Redraw,
                    Closing::Save => self.save(Purpose::SaveAndClose),
                }
            }
        }
    }
}

/// Geometry of the work area: the field on top, the palette below it,
/// then the lines, the status line at the bottom.
impl Demo {
    fn line_height(&self) -> i32 {
        self.kit.font.height
    }

    fn field_rect(&self) -> Rect {
        let inner = self.layout.work_inner();
        let label = self.kit.font.str_width("Line ") + PAD;
        let h = self.line_height() + 6;
        Rect::new(inner.x + label, inner.y + PAD, inner.w - label - PAD, h)
    }

    fn palette_rect(&self) -> Rect {
        let below = self.field_rect().bottom() + PAD;
        let h = if self.palette { SWATCH } else { 0 };
        Rect::new(
            self.layout.work_inner().x + PAD,
            below,
            WIMP.len() as i32 * SWATCH,
            h,
        )
    }

    fn swatch_at(&self, x: i32, y: i32) -> Option<usize> {
        let r = self.palette_rect();
        r.contains(x, y).then(|| ((x - r.x) / SWATCH) as usize)
    }

    fn status_rect(&self) -> Rect {
        let inner = self.layout.work_inner();
        let h = self.line_height() + 4;
        Rect::new(inner.x, inner.bottom() - h, inner.w, h)
    }

    fn text_rect(&self) -> Rect {
        let inner = self.layout.work_inner();
        let top = self.palette_rect().bottom() + PAD;
        Rect::new(inner.x, top, inner.w, self.status_rect().y - top)
    }

    fn rows(&self) -> usize {
        (self.text_rect().h / self.line_height().max(1)).max(1) as usize
    }

    fn extent(&self) -> Extent {
        Extent {
            total: self.lines.len().max(1) as i32,
            visible: self.rows() as i32,
            offset: self.top as i32,
        }
    }
}

/// Drawing, back to front.
impl Demo {
    fn draw_field(&self, canvas: &mut Canvas) {
        let r = self.field_rect();
        let font = &self.kit.font;
        let label_x = self.layout.work_inner().x + PAD;
        font.draw_str(canvas, label_x, r.y + 3, "Line", BLACK);
        let focused = self.focused && self.picker.is_none() && self.asking.is_none();
        self.field.draw(canvas, r, font, focused);
    }

    fn draw_palette(&self, canvas: &mut Canvas) {
        if !self.palette {
            return;
        }
        let r = self.palette_rect();
        for (i, colour) in WIMP.iter().enumerate() {
            let swatch = Rect::new(r.x + i as i32 * SWATCH, r.y, SWATCH, SWATCH);
            canvas.fill(swatch, *colour);
            canvas.frame(swatch, if i == self.ink { BLACK } else { GREY4 });
        }
    }

    fn draw_lines(&self, canvas: &mut Canvas) {
        let r = self.text_rect();
        let ink = WIMP[self.ink];
        let shown = self.lines.iter().skip(self.top).take(self.rows());
        for (i, line) in shown.enumerate() {
            let y = r.y + i as i32 * self.line_height();
            self.kit.font.draw_str(canvas, r.x + PAD, y, line, ink);
        }
    }

    fn draw_status(&self, canvas: &mut Canvas) {
        let r = self.status_rect();
        canvas.fill(r, GREY1);
        canvas.fill(Rect::new(r.x, r.y, r.w, 1), GREY4);
        let kit = Rc::clone(&self.kit);
        let text = self
            .popups
            .hover_help(&self.menu_context(&kit))
            .or_else(|| self.message.clone())
            .unwrap_or_else(|| format!("{} lines", self.lines.len()));
        kit.font.draw_str(canvas, r.x + PAD, r.y + 3, &text, BLACK);
    }
}

impl View for Demo {
    fn handle(&mut self, input: Input) -> Action<Demo> {
        if matches!(input, Input::Key(_) | Input::Char(_)) {
            self.message = None;
        }
        self.dispatch(input)
    }

    fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(self.layout.rect(Part::Work), WHITE);
        self.draw_field(canvas);
        self.draw_palette(canvas);
        self.draw_lines(canvas);
        self.draw_status(canvas);
        let title = self.title();
        let window = Furniture {
            title: &title,
            focused: self.focused,
            vertical: self.extent(),
            horizontal: Extent::default(),
        };
        furniture::draw(canvas, &self.layout, &self.kit.font, &window);
        if let Some((picker, _)) = &self.picker {
            picker.draw(canvas, self.window(), &self.kit.font);
        }
        if let Some(dialog) = &self.asking {
            dialog.draw(canvas, self.window(), &self.kit.font);
        }
        self.popups.draw(canvas, &self.kit.font);
    }

    fn title(&self) -> String {
        let name = self
            .path
            .as_ref()
            .map_or("<Untitled>".into(), |p| p.display().to_string());
        if self.modified {
            format!("{name} *")
        } else {
            name
        }
    }

    fn report(&mut self, message: String) {
        self.message = Some(message);
    }

    fn new_window(&mut self) -> Option<Demo> {
        Some(Demo::new(Rc::clone(&self.kit)))
    }

    fn absorb(&mut self, snapshot: &[u8]) -> bool {
        let Some(text) = Document::parse(snapshot).and_then(|d| String::from_utf8(d.bytes).ok())
        else {
            return false;
        };
        let lines: Vec<String> = text.lines().map(String::from).collect();
        if lines != self.lines {
            self.lines = lines;
            self.modified = true;
            self.top = self.top.min(self.lines.len().saturating_sub(1));
        }
        true
    }

    fn snapshot(&self) -> Option<Vec<u8>> {
        let kept = Document {
            path: self.path.clone(),
            modified: self.modified,
            bytes: self.text().into_bytes(),
        };
        Some(kept.to_bytes())
    }
}

/// How the menus look for this window: ticks, shortcuts, help and the
/// ink menu built from the palette.
impl MenuHost for Demo {
    fn known(&self, calls: &[Call]) -> bool {
        calls
            .iter()
            .all(|c| COMMANDS.iter().any(|(name, _)| *name == c.name))
    }

    fn ticked(&self, calls: &[Call]) -> bool {
        match calls {
            [call] if call.name == "PALETTE" => self.palette,
            [call] if call.name == "INK" => call.int() == Some(self.ink as i64),
            _ => false,
        }
    }

    fn shortcut(&self, calls: &[Call]) -> Option<String> {
        self.kit.keys.key_for(calls).map(|stroke| stroke.label())
    }

    fn help(&self, calls: &[Call]) -> Option<String> {
        let name = &calls.first()?.name;
        COMMANDS
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, help)| (*help).into())
    }

    fn dynamic(&self, name: &str) -> Option<MenuDef> {
        (name == "INKS").then(|| MenuDef {
            title: "Ink".into(),
            entries: COLOUR_NAMES
                .iter()
                .enumerate()
                .map(|(i, name)| Entry {
                    label: format!("{i:>2} {name}"),
                    command: Some(vec![Call::new("INK").with(i as i64)]),
                    submenu: None,
                    separator_after: i == 7,
                })
                .collect(),
        })
    }
}
