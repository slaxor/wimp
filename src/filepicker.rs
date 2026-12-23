// SPDX-License-Identifier: GPL-3.0-only
//! A Filer-like file picker for Open and Save: a directory listing with
//! the parent as `^`, a name field and OK/Cancel, drawn over the window.
//!
//! Clicking an entry puts its name in the field (directories end in
//! `/`), double-clicking or Return takes the field: a directory is
//! entered, a file chosen. The field also takes paths, absolute, relative
//! or with `~/`, and is edited like any [`TextField`]; Backspace in an
//! empty field goes to the parent. Saving over an existing file needs a second OK.
//! Names show without their `,xxx` filetype suffix, as on RISC OS; a file
//! chosen by such a name keeps it, and a save picker with a filetype gives
//! the chosen name that type's suffix. Each name has its icon
//! ([`crate::icons`]). A picker for some kinds of file only
//! ([`FilePicker::only`], and [`FilePicker::typed`] for its type) lists
//! the others once the user ticks All files in its title bar.
//!
//! The picker is drawn over the window and gets its input until it reports
//! [`PickEvent::Chosen`] or [`PickEvent::Cancelled`]:
//!
//! ```
//! use wimp::canvas::Rect;
//! use wimp::filepicker::{FilePicker, PickEvent, PickMode};
//! use wimp::font::Font;
//! use wimp::input::Input;
//! use wimp::keymap::{Key, Stroke};
//!
//! let dir = std::env::temp_dir().join(format!("wimp-picker-{}", std::process::id()));
//! std::fs::create_dir_all(&dir)?;
//! let mut picker = FilePicker::new(PickMode::Save, &dir, "").typed(0xaff, "drawing");
//! assert_eq!(picker.name(), "drawing");
//!
//! let (window, font) = (Rect::new(0, 0, 640, 480), Font::spleen());
//! let enter = Input::Key(Stroke::plain(Key::Return));
//! assert_eq!(picker.handle(enter, window, &font), PickEvent::Chosen(dir.join("drawing,aff")));
//! # std::fs::remove_dir(&dir)?;
//! # Ok::<(), std::io::Error>(())
//! ```

use std::path::{Path, PathBuf};

use crate::button;
use crate::canvas::{Canvas, Rect};
use crate::field::TextField;
use crate::filetype::{self, Kind};
use crate::font::Font;
use crate::icons;
use crate::input::{Button, Input};
use crate::keymap::{Key, Stroke};
use crate::palette::{BLACK, CREAM, DARK_BLUE, GREY1, GREY4, RED, WHITE};
use crate::store::{self, Entry as Item};

const PARENT: &str = "^";
const PAD: i32 = 4;
const ICON: i32 = 16;
const ALL_FILES: &str = "All files";

/// Whether the picker opens an existing file or names one to save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickMode {
    /// Pick an existing file.
    Open,
    /// Name a file to write, existing or not.
    Save,
}

/// What a picker reports after an input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickEvent {
    /// Nothing to do.
    None,
    /// The picker changed: draw it again.
    Redraw,
    /// The user chose this file.
    Chosen(PathBuf),
    /// The user gave up.
    Cancelled,
}

/// An open file picker.
pub struct FilePicker {
    mode: PickMode,
    dir: PathBuf,
    wanted: PathBuf,
    items: Vec<Item>,
    selected: Option<usize>,
    top: usize,
    name: TextField,
    note: Option<String>,
    overwrite: Option<PathBuf>,
    filetype: Option<u16>,
    /// The kinds of file listed; all when empty, or when `all`.
    only: Vec<Kind>,
    all: bool,
}

/// Where the parts of the picker are.
struct Geometry {
    panel: Rect,
    list: Rect,
    row: i32,
    rows: usize,
    field: Rect,
    ok: Rect,
    cancel: Rect,
    /// The All files switch, where the picker lists some kinds only.
    all: Option<Rect>,
}

impl FilePicker {
    /// A picker in `dir`, with `name` already in the field.
    pub fn new(mode: PickMode, dir: &Path, name: &str) -> FilePicker {
        let mut p = FilePicker {
            mode,
            dir: PathBuf::new(),
            wanted: PathBuf::new(),
            items: Vec::new(),
            selected: None,
            top: 0,
            name: TextField::new(name),
            note: None,
            overwrite: None,
            filetype: None,
            only: Vec::new(),
            all: false,
        };
        p.enter(dir);
        p
    }

    /// A picker for saving next to `current` (or in the working
    /// directory), under its name.
    pub fn save(current: Option<&Path>) -> FilePicker {
        let name = current
            .and_then(Path::file_name)
            .map(|n| filetype::shown(&n.to_string_lossy()).to_owned())
            .unwrap_or_default();
        FilePicker::new(PickMode::Save, &start_dir(current), &name)
    }

    /// A picker for opening a file next to `current`.
    pub fn open(current: Option<&Path>) -> FilePicker {
        FilePicker::new(PickMode::Open, &start_dir(current), "")
    }

    /// Saves as `filetype`, with `untitled` in an empty name field.
    pub fn typed(mut self, filetype: u16, untitled: &str) -> FilePicker {
        self.filetype = Some(filetype);
        if self.name.is_empty() {
            self.name.set(untitled);
        }
        if self.only.is_empty() {
            self = self.only(&[Kind::Type(filetype)]);
        }
        self
    }

    /// Lists directories and files of `kinds` only, until the user
    /// switches to All files.
    pub fn only(mut self, kinds: &[Kind]) -> FilePicker {
        self.only = kinds.to_vec();
        self.enter(&self.dir.clone());
        self
    }

    /// Whether the picker lists the file `name`.
    fn lists(&self, name: &str) -> bool {
        self.all || self.only.is_empty() || self.only.iter().any(|k| k.matches(name))
    }

    /// Whether this picker opens or saves.
    pub fn mode(&self) -> PickMode {
        self.mode
    }

    /// The text in the name field.
    pub fn name(&self) -> &str {
        self.name.text()
    }

    /// The directory shown.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Files in `dir` arrived, from a host or a mount: the directory
    /// that could not be listed yet lists now.
    pub fn files_arrived(&mut self, dir: &Path) {
        if dir == self.wanted && self.wanted != self.dir {
            self.enter(&self.wanted.clone());
        }
    }

    fn enter(&mut self, dir: &Path) {
        self.wanted = dir.to_path_buf();
        match list(dir) {
            Ok(mut items) => {
                items.retain(|i| i.dir || self.lists(&i.name));
                self.dir = dir.to_path_buf();
                self.items = items;
                if self.dir.parent().is_some() {
                    self.items.insert(
                        0,
                        Item {
                            name: PARENT.into(),
                            dir: true,
                        },
                    );
                }
                self.selected = None;
                self.top = 0;
                self.note = None;
            }
            Err(e) => self.note = Some(format!("{}: {e}", dir.display())),
        }
    }

    /// Handles input while the picker is open; `bounds` is the window.
    pub fn handle(&mut self, input: Input, bounds: Rect, font: &Font) -> PickEvent {
        let g = self.geometry(bounds, font);
        match input {
            Input::Char(c) if !c.is_control() => {
                self.name.insert(c);
                self.overwrite = None;
                PickEvent::Redraw
            }
            Input::Key(stroke) => self.key(stroke, &g),
            Input::Press { x, y, button } => self.press(x, y, button, &g, font),
            Input::Repeat { x, y, count: 2 } if g.list.contains(x, y) => self.ok(),
            Input::Wheel(lines) => {
                self.scroll(-(lines as isize) * 3, &g);
                PickEvent::Redraw
            }
            Input::CloseRequest => PickEvent::Cancelled,
            _ => PickEvent::None,
        }
    }

    /// List keys move the selection, the rest edit the name field.
    fn key(&mut self, stroke: Stroke, g: &Geometry) -> PickEvent {
        match stroke.key {
            Key::Escape => return PickEvent::Cancelled,
            Key::Return => return self.ok(),
            Key::Backspace if self.name.is_empty() => self.up(),
            Key::Up => self.step(-1, g),
            Key::Down => self.step(1, g),
            Key::PageUp => self.step(-(g.rows as isize), g),
            Key::PageDown => self.step(g.rows as isize, g),
            _ if self.name.key(stroke) => self.overwrite = None,
            _ => return PickEvent::None,
        }
        PickEvent::Redraw
    }

    fn press(&mut self, x: i32, y: i32, button: Button, g: &Geometry, font: &Font) -> PickEvent {
        if g.field.contains(x, y) {
            self.name.click(x, g.field, font);
            return PickEvent::Redraw;
        }
        if g.ok.contains(x, y) {
            return self.ok();
        }
        if g.cancel.contains(x, y) {
            return PickEvent::Cancelled;
        }
        if g.all.is_some_and(|r| r.contains(x, y)) {
            self.all = !self.all;
            self.enter(&self.dir.clone());
            return PickEvent::Redraw;
        }
        if g.list.contains(x, y) && button != Button::Menu {
            let i = self.top + ((y - g.list.y - 2) / g.row) as usize;
            if i < self.items.len() {
                self.choose(i);
            }
            return PickEvent::Redraw;
        }
        PickEvent::None
    }

    fn choose(&mut self, i: usize) {
        self.selected = Some(i);
        let item = &self.items[i];
        let name = if item.dir && item.name != PARENT {
            format!("{}/", item.name)
        } else {
            filetype::shown(&item.name).to_owned()
        };
        self.name.set(&name);
        self.overwrite = None;
    }

    fn step(&mut self, by: isize, g: &Geometry) {
        if self.items.is_empty() {
            return;
        }
        let last = self.items.len() as isize - 1;
        let from = self.selected.map_or(-1, |s| s as isize);
        let i = (from + by).clamp(0, last) as usize;
        self.choose(i);
        if i < self.top {
            self.top = i;
        } else if i >= self.top + g.rows {
            self.top = i + 1 - g.rows;
        }
    }

    fn scroll(&mut self, by: isize, g: &Geometry) {
        let max = self.items.len().saturating_sub(g.rows) as isize;
        self.top = (self.top as isize + by).clamp(0, max) as usize;
    }

    fn up(&mut self) {
        if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
            self.enter(&parent);
        }
    }

    /// Takes the name field: enters a directory or chooses a file.
    fn ok(&mut self) -> PickEvent {
        let name = self.name.text().trim().to_string();
        if name.is_empty() {
            self.note = Some("Choose or type a name".into());
            return PickEvent::Redraw;
        }
        if name == PARENT {
            self.up();
            self.name.set("");
            return PickEvent::Redraw;
        }
        let path = resolve(&self.dir, &self.real_name(&name));
        if store::is_dir(&path) {
            self.enter(&path);
            self.name.set("");
            return PickEvent::Redraw;
        }
        let path = match (self.mode, self.filetype) {
            (PickMode::Save, Some(t)) => filetype::with(&path, t),
            _ => path,
        };
        match self.mode {
            PickMode::Open if store::is_file(&path) => PickEvent::Chosen(path),
            PickMode::Open => {
                self.note = Some(format!("No file {}", path.display()));
                PickEvent::Redraw
            }
            PickMode::Save if store::exists(&path) && self.overwrite.as_ref() != Some(&path) => {
                self.note = Some("File exists: OK again replaces it".into());
                self.overwrite = Some(path);
                PickEvent::Redraw
            }
            PickMode::Save => PickEvent::Chosen(path),
        }
    }

    /// `name` as typed, as the file in the directory shown so is called:
    /// with its type.
    fn real_name(&self, name: &str) -> String {
        self.items
            .iter()
            .find(|i| !i.dir && filetype::shown(&i.name) == name)
            .map_or_else(|| name.to_owned(), |i| i.name.clone())
    }

    fn geometry(&self, bounds: Rect, font: &Font) -> Geometry {
        let w = (bounds.w - 40).clamp(160, 480);
        let h = (bounds.h - 40).clamp(140, 400);
        let panel = Rect::new(
            bounds.x + (bounds.w - w) / 2,
            bounds.y + (bounds.h - h) / 2,
            w,
            h,
        );
        let line = font.height + 2 * PAD;
        let row = font.height + 2;
        let bottom = panel.bottom() - PAD - line;
        let note = line;
        let list = Rect::new(
            panel.x + PAD,
            panel.y + line + PAD,
            panel.w - 2 * PAD,
            (bottom - PAD - note - (panel.y + line + PAD)).max(row),
        );
        let button_w = 8 * font.width + 2 * PAD;
        let ok = Rect::new(panel.right() - PAD - button_w, bottom, button_w, line);
        let cancel = Rect::new(ok.x - PAD - button_w, bottom, button_w, line);
        let field = Rect::new(panel.x + PAD, bottom, cancel.x - 2 * PAD - panel.x, line);
        let all_w = font.str_width(ALL_FILES) + font.height + 3 * PAD;
        let all = (!self.only.is_empty())
            .then(|| Rect::new(panel.right() - 1 - all_w, panel.y + 1, all_w, line - 1));
        Geometry {
            panel,
            list,
            row,
            rows: ((list.h - 4) / row).max(1) as usize,
            field,
            ok,
            cancel,
            all,
        }
    }

    /// Draws the picker over the window.
    pub fn draw(&self, canvas: &mut Canvas, bounds: Rect, font: &Font) {
        let g = self.geometry(bounds, font);
        let p = g.panel;
        canvas.fill(p, GREY1);
        canvas.frame(p, BLACK);
        let title_bar = Rect::new(p.x + 1, p.y + 1, p.w - 2, g.list.y - PAD - p.y - 1);
        canvas.fill(title_bar, CREAM);
        let title = match self.mode {
            PickMode::Open => "Open",
            PickMode::Save => "Save as",
        };
        let path = format!("{title}: {}", self.dir.display());
        let path_bar = Rect {
            w: g.all.map_or(title_bar.w, |r| r.x - title_bar.x),
            ..title_bar
        };
        text(canvas, font, path_bar, &path, BLACK, true);
        if let Some(r) = g.all {
            let side = font.height - 4;
            let tick = Rect::new(r.x + PAD, r.y + (r.h - side) / 2, side, side);
            canvas.fill(tick, WHITE);
            canvas.frame(tick, BLACK);
            if self.all {
                canvas.fill(tick.inset(3), BLACK);
            }
            let label = Rect::new(tick.right(), r.y, r.right() - tick.right(), r.h);
            text(canvas, font, label, ALL_FILES, BLACK, false);
        }
        canvas.fill(g.list, WHITE);
        canvas.bevel(g.list, GREY4, WHITE);
        for (n, item) in self.items.iter().enumerate().skip(self.top).take(g.rows) {
            let y = g.list.y + 2 + (n - self.top) as i32 * g.row;
            let r = Rect::new(g.list.x + 2, y, g.list.w - 4, g.row);
            let chosen = self.selected == Some(n);
            if chosen {
                canvas.fill(r, DARK_BLUE);
            }
            let ink = if chosen { WHITE } else { BLACK };
            let side = g.row.min(ICON);
            let icon = Rect::new(r.x + 2, y + (g.row - side) / 2, side, side);
            icons::draw(canvas, icon, &item.name, item.dir, font);
            let label = if item.dir && item.name != PARENT {
                format!("{}/", item.name)
            } else {
                filetype::shown(&item.name).to_owned()
            };
            text(
                canvas,
                font,
                Rect::new(r.x + ICON + 2, y, r.w - ICON - 4, g.row),
                &label,
                ink,
                false,
            );
        }
        if let Some(note) = &self.note {
            let y = g.list.bottom() + PAD;
            text(
                canvas,
                font,
                Rect::new(p.x + PAD, y, p.w - 2 * PAD, font.height),
                note,
                RED,
                false,
            );
        }
        self.name.draw(canvas, g.field, font, true);
        let action = match self.mode {
            PickMode::Open => "Open",
            PickMode::Save => "Save",
        };
        button::draw(canvas, g.cancel, font, "Cancel", false);
        button::draw(canvas, g.ok, font, action, true);
    }
}

/// Draws `s` into `r`, keeping its end when `tail` and it does not fit;
/// returns where the text ends.
fn text(canvas: &mut Canvas, font: &Font, r: Rect, s: &str, ink: u32, tail: bool) -> i32 {
    let fits = ((r.w - 2 * PAD) / font.width.max(1)).max(1) as usize;
    let chars: Vec<char> = s.chars().collect();
    let shown: String = if chars.len() <= fits {
        s.into()
    } else if tail {
        chars[chars.len() - fits..].iter().collect()
    } else {
        chars[..fits].iter().collect()
    };
    let (x, y) = (r.x + PAD, r.y + (r.h - font.height) / 2);
    x + font.draw_str(canvas, x, y, &shown, ink)
}

fn start_dir(current: Option<&Path>) -> PathBuf {
    current
        .and_then(Path::parent)
        .filter(|p| store::is_dir(p))
        .map(Path::to_path_buf)
        .or_else(store::current_dir)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// `name` relative to `dir`, `~/` meaning the home directory.
fn resolve(dir: &Path, name: &str) -> PathBuf {
    let path = match (name.strip_prefix("~/"), store::home()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => dir.join(name),
    };
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                clean.pop();
            }
            std::path::Component::CurDir => {}
            other => clean.push(other),
        }
    }
    clean
}

/// Directories first, then files, each by name ignoring case; dot files
/// left out.
fn list(dir: &Path) -> std::io::Result<Vec<Item>> {
    let mut items: Vec<Item> = store::list(dir)?
        .into_iter()
        .filter(|i| !i.name.starts_with('.'))
        .collect();
    items.sort_by_key(|i| (!i.dir, i.name.to_lowercase()));
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A directory with `sub/inner.txt`, `b.txt`, `A.txt` and `.hidden`.
    struct Tree(PathBuf);

    impl Tree {
        fn new(tag: &str) -> Tree {
            let root =
                std::env::temp_dir().join(format!("wimp-picker-{tag}-{}", std::process::id()));
            fs::create_dir_all(root.join("sub")).expect("temp dir");
            for f in ["sub/inner.txt", "b.txt", "A.txt", ".hidden"] {
                fs::write(root.join(f), f).expect("temp file");
            }
            Tree(root)
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            if let Err(e) = fs::remove_dir_all(&self.0) {
                eprintln!("{}: {e}", self.0.display());
            }
        }
    }

    const BOUNDS: Rect = Rect::new(0, 0, 640, 480);

    fn send(p: &mut FilePicker, input: Input) -> PickEvent {
        p.handle(input, BOUNDS, &Font::spleen())
    }

    fn key(p: &mut FilePicker, k: Key) -> PickEvent {
        send(p, Input::Key(Stroke::plain(k)))
    }

    fn typed(p: &mut FilePicker, s: &str) {
        s.chars().for_each(|c| {
            send(p, Input::Char(c));
        });
    }

    fn names(p: &FilePicker) -> Vec<&str> {
        p.items.iter().map(|i| i.name.as_str()).collect()
    }

    #[test]
    fn lists_directories_first_without_dot_files() {
        let t = Tree::new("list");
        let p = FilePicker::open(Some(&t.0.join("b.txt")));
        assert_eq!(names(&p), ["^", "sub", "A.txt", "b.txt"]);
    }

    #[test]
    fn a_directory_that_was_not_there_lists_once_its_files_arrive() {
        let t = Tree::new("arrive");
        let later = t.0.join("later");
        let mut p = FilePicker::new(PickMode::Save, &later, "x");
        assert!(p.note.is_some());
        fs::create_dir(&later).expect("temp dir");
        fs::write(later.join("c.txt"), "c").expect("temp file");
        p.files_arrived(&t.0.join("sub"));
        assert!(p.note.is_some(), "other directories change nothing");
        p.files_arrived(&later);
        assert_eq!(
            (p.dir(), names(&p), p.note.as_deref()),
            (later.as_path(), vec!["^", "c.txt"], None)
        );
        assert_eq!(p.name(), "x", "the name typed stays");
    }

    #[test]
    fn keys_walk_into_directories_and_choose_files() {
        let t = Tree::new("keys");
        let mut p = FilePicker::new(PickMode::Open, &t.0, "");
        key(&mut p, Key::Down);
        key(&mut p, Key::Down);
        assert_eq!(p.name(), "sub/");
        key(&mut p, Key::Return);
        assert_eq!(p.dir(), t.0.join("sub"));
        key(&mut p, Key::Down);
        key(&mut p, Key::Down);
        assert_eq!(
            key(&mut p, Key::Return),
            PickEvent::Chosen(t.0.join("sub/inner.txt"))
        );
        let mut p = FilePicker::new(PickMode::Open, &t.0.join("sub"), "");
        key(&mut p, Key::Backspace);
        assert_eq!(p.dir(), t.0, "backspace in an empty field goes up");
    }

    #[test]
    fn typed_names_and_paths() {
        let t = Tree::new("typed");
        let cases = [
            ("A.txt", Some(t.0.join("A.txt"))),
            ("sub/inner.txt", Some(t.0.join("sub/inner.txt"))),
            ("sub/../b.txt", Some(t.0.join("b.txt"))),
            ("missing", None),
        ];
        for (name, want) in cases {
            let mut p = FilePicker::new(PickMode::Open, &t.0, "");
            typed(&mut p, name);
            let got = key(&mut p, Key::Return);
            match want {
                Some(path) => assert_eq!(got, PickEvent::Chosen(path), "{name}"),
                None => assert!(p.note.is_some(), "{name} complains"),
            }
        }
    }

    #[test]
    fn pickers_list_their_kinds_until_switched_to_all_files() {
        let t = Tree::new("kinds");
        for name in ["logo,aff", "notes,fff", "ode.ly", "plain"] {
            fs::write(t.0.join(name), "x").expect("temp file");
        }
        let start = t.0.join("x");
        let cases: [(&[Kind], &[&str]); 5] = [
            (
                &[],
                &["A.txt", "b.txt", "logo,aff", "notes,fff", "ode.ly", "plain"],
            ),
            (&[Kind::Type(0xaff)], &["logo,aff"]),
            (&[Kind::Extension("ly")], &["ode.ly"]),
            (&[Kind::Type(filetype::TEXT)], &["notes,fff", "plain"]),
            (
                &[Kind::Extension("txt"), Kind::Extension("ly")],
                &["A.txt", "b.txt", "ode.ly"],
            ),
        ];
        for (kinds, want) in cases {
            let p = FilePicker::open(Some(&start)).only(kinds);
            let files: Vec<&str> = names(&p)
                .into_iter()
                .filter(|n| *n != "^" && *n != "sub")
                .collect();
            assert_eq!(files, want, "{kinds:?}");
        }
        let mut p = FilePicker::save(Some(&start)).typed(0xaff, "Drawing");
        assert_eq!(
            names(&p).into_iter().filter(|n| *n == "notes,fff").count(),
            0
        );
        let font = Font::spleen();
        let bounds = Rect::new(0, 0, 600, 400);
        let all = p.geometry(bounds, &font).all.expect("an All files switch");
        let press = Input::Press {
            x: all.x + 2,
            y: all.y + 2,
            button: Button::Select,
        };
        assert_eq!(p.handle(press, bounds, &font), PickEvent::Redraw);
        assert!(
            names(&p).contains(&"notes,fff"),
            "all files after the switch"
        );
        let unfiltered = FilePicker::open(Some(&start));
        assert!(
            unfiltered.geometry(bounds, &font).all.is_none(),
            "no switch without kinds"
        );
    }

    #[test]
    fn typed_files_show_without_their_type_and_keep_it() {
        let t = Tree::new("typed-names");
        fs::write(t.0.join("logo,aff"), "draw").expect("temp file");
        fs::write(t.0.join("notes,fff"), "text").expect("temp file");
        let mut p = FilePicker::save(Some(&t.0.join("notes,fff")));
        assert_eq!(p.name(), "notes");
        assert!(
            names(&p).contains(&"logo,aff"),
            "the real names stay behind"
        );
        let cases = [
            (None, "notes", t.0.join("notes,fff")),
            (None, "fresh", t.0.join("fresh")),
            (Some(0xaff), "logo", t.0.join("logo,aff")),
            (Some(0xaff), "plan", t.0.join("plan,aff")),
        ];
        for (filetype, name, want) in cases {
            p.filetype = filetype;
            p.name.set(name);
            let mut got = key(&mut p, Key::Return);
            if got == PickEvent::Redraw {
                got = key(&mut p, Key::Return);
            }
            assert_eq!(got, PickEvent::Chosen(want), "{name} as {filetype:?}");
        }
    }

    #[test]
    fn saving_over_a_file_needs_a_second_ok() {
        let t = Tree::new("save");
        let mut p = FilePicker::save(Some(&t.0.join("b.txt")));
        assert_eq!(p.name(), "b.txt");
        assert_eq!(key(&mut p, Key::Return), PickEvent::Redraw);
        assert_eq!(
            key(&mut p, Key::Return),
            PickEvent::Chosen(t.0.join("b.txt"))
        );
        let mut p = FilePicker::save(Some(&t.0.join("new.txt")));
        assert_eq!(
            key(&mut p, Key::Return),
            PickEvent::Chosen(t.0.join("new.txt"))
        );
    }

    #[test]
    fn typed_saves_get_the_filetype_suffix() {
        let t = Tree::new("filetype");
        let mut p = FilePicker::save(None).typed(0xAFF, "DrawFile");
        assert_eq!(
            p.name(),
            "DrawFile",
            "the type is the picker's, not the name's"
        );
        send(
            &mut p,
            Input::Key(Stroke {
                key: Key::Char('u'),
                ctrl: true,
                shift: false,
            }),
        );
        assert_eq!(p.name(), "", "Ctrl-U clears the field");
        let cases = [
            ("pic", t.0.join("pic,aff")),
            ("pic,aff", t.0.join("pic,aff")),
            ("b.txt", t.0.join("b.txt,aff")),
        ];
        for (name, want) in cases {
            let mut p = FilePicker::new(PickMode::Save, &t.0, name).typed(0xAFF, "DrawFile");
            assert_eq!(key(&mut p, Key::Return), PickEvent::Chosen(want), "{name}");
        }
    }

    #[test]
    fn mouse_picks_and_double_click_takes() {
        let t = Tree::new("mouse");
        let mut p = FilePicker::new(PickMode::Open, &t.0, "");
        let font = Font::spleen();
        let g = p.geometry(BOUNDS, &font);
        let row = |i: i32| (g.list.x + 20, g.list.y + 2 + i * g.row + g.row / 2);
        let (x, y) = row(2);
        send(
            &mut p,
            Input::Press {
                x,
                y,
                button: Button::Select,
            },
        );
        assert_eq!(p.name(), "A.txt");
        let double = send(&mut p, Input::Repeat { x, y, count: 2 });
        assert_eq!(double, PickEvent::Chosen(t.0.join("A.txt")));
        let (cx, cy) = (g.cancel.x + 2, g.cancel.y + 2);
        let cancel = send(
            &mut p,
            Input::Press {
                x: cx,
                y: cy,
                button: Button::Select,
            },
        );
        assert_eq!(cancel, PickEvent::Cancelled);
        assert_eq!(key(&mut p, Key::Escape), PickEvent::Cancelled);
    }

    #[test]
    fn the_name_is_edited_in_the_middle() {
        let t = Tree::new("edit");
        let mut p = FilePicker::new(PickMode::Save, &t.0, "drwing,aff");
        for k in [Key::Home, Key::Right, Key::Right] {
            key(&mut p, k);
        }
        typed(&mut p, "a");
        assert_eq!(p.name(), "drawing,aff");
        let field = p.geometry(BOUNDS, &Font::spleen()).field;
        let press = Input::Press {
            x: field.x + 4,
            y: field.y + field.h / 2,
            button: Button::Select,
        };
        assert_eq!(send(&mut p, press), PickEvent::Redraw);
        key(&mut p, Key::Delete);
        assert_eq!(p.name(), "rawing,aff", "the click put the caret first");
    }

    #[test]
    fn draws_inside_small_windows() {
        let t = Tree::new("draw");
        let p = FilePicker::new(
            PickMode::Save,
            &t.0,
            "a-rather-long-file-name-that-does-not-fit.aff",
        );
        for (w, h) in [(640, 480), (200, 150)] {
            let mut px = vec![0u32; (w * h) as usize];
            let mut canvas = Canvas::new(&mut px, w, h);
            p.draw(
                &mut canvas,
                Rect::new(0, 0, w as i32, h as i32),
                &Font::spleen(),
            );
            assert!(px.contains(&CREAM), "title bar at {w}x{h}");
        }
    }
}
