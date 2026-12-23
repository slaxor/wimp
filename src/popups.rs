// SPDX-License-Identifier: GPL-3.0-only
//! The stack of open menus: a root menu plus cascading submenus built from
//! a [`MenuSet`]. What entries do, and how they look (ticked, shaded,
//! shortcut, help), the application answers through [`MenuHost`].
//!
//! ```
//! use wimp::canvas::Rect;
//! use wimp::command::Call;
//! use wimp::font::Font;
//! use wimp::input::Button;
//! use wimp::menus::MenuSet;
//! use wimp::popups::{MenuContext, MenuEvent, MenuHost, Popups};
//!
//! struct App;
//!
//! impl MenuHost for App {
//!     fn known(&self, calls: &[Call]) -> bool {
//!         calls.iter().all(|c| c.name != "PRINT")
//!     }
//!     fn ticked(&self, _calls: &[Call]) -> bool {
//!         false
//!     }
//!     fn shortcut(&self, calls: &[Call]) -> Option<String> {
//!         (calls == [Call::new("SAVE")]).then(|| "F3".into())
//!     }
//!     fn help(&self, _calls: &[Call]) -> Option<String> {
//!         None
//!     }
//! }
//!
//! let menus = MenuSet::parse(".App \"App\"\n \"Save\" SAVE\n \"Print\" PRINT\n", &[])
//!     .expect("valid menus");
//! let font = Font::spleen();
//! let ctx = MenuContext { menus: &menus, host: &App, font: &font, bounds: Rect::new(0, 0, 640, 480) };
//! let mut popups = Popups::default();
//! popups.open("App", 100, 100, &ctx);
//! let menu = popups.shown().next().expect("open");
//! assert_eq!(menu.menu.items[0].shortcut.as_deref(), Some("F3"));
//! assert!(menu.menu.items[1].shaded, "PRINT is not known");
//!
//! let save = menu.items[0];
//! let chosen = popups.press(save.x + 1, save.y + 1, Button::Select, &ctx);
//! assert_eq!(chosen, MenuEvent::Run { calls: vec![Call::new("SAVE")], keep_open: false });
//! assert!(!popups.is_open());
//! ```

use std::borrow::Cow;

use crate::canvas::{Canvas, Rect};
use crate::command::Call;
use crate::font::Font;
use crate::input::Button;
use crate::menu::{Item, Menu, Open};
use crate::menus::{Entry, MenuDef, MenuSet, Submenu};

/// The application side of the menus.
pub trait MenuHost {
    /// Whether the application implements every one of `calls`.
    fn known(&self, calls: &[Call]) -> bool;
    /// Whether the entry running `calls` shows a tick.
    fn ticked(&self, calls: &[Call]) -> bool;
    /// The key label shown beside the entry running `calls`.
    fn shortcut(&self, calls: &[Call]) -> Option<String>;
    /// Interactive help for the entry running `calls`.
    fn help(&self, calls: &[Call]) -> Option<String>;
    /// A menu the application builds itself, named in a menus file as
    /// `> NAME` without a dot; `None` shades the entry.
    fn dynamic(&self, _name: &str) -> Option<MenuDef> {
        None
    }
}

/// What the menus need to build and place themselves.
pub struct MenuContext<'a> {
    /// The menus file's menus.
    pub menus: &'a MenuSet,
    /// The application.
    pub host: &'a dyn MenuHost,
    /// The font menus are drawn in.
    pub font: &'a Font,
    /// The window area menus must stay inside.
    pub bounds: Rect,
}

/// The outcome of a press or motion while menus are open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    /// Nothing to do.
    None,
    /// The menus changed: draw them again.
    Redraw,
    /// Run `calls`; with Adjust the menus stay open and should be
    /// [`Popups::refresh`]ed afterwards.
    Run {
        /// What the chosen entry runs.
        calls: Vec<Call>,
        /// Whether the menus are still open (Adjust, or torn off).
        keep_open: bool,
    },
    /// The press was not on the torn-off menus, which stay open: it is
    /// for whatever is under the pointer.
    Outside,
}

struct Level {
    open: Open,
    source: Submenu,
    parent_item: Option<usize>,
}

/// A menu held by its title bar, and where the pointer was.
struct Grab {
    level: usize,
    x: i32,
    y: i32,
}

/// Menus currently on screen, the root menu first. Dragged by a title
/// bar, they are torn off: they stay open after a choice, until their
/// close box or Escape, and let presses elsewhere through.
#[derive(Default)]
pub struct Popups {
    levels: Vec<Level>,
    root: String,
    torn: bool,
    grab: Option<Grab>,
}

impl Popups {
    /// Whether any menu is showing.
    pub fn is_open(&self) -> bool {
        !self.levels.is_empty()
    }

    /// The open menus, the root menu first.
    pub fn shown(&self) -> impl ExactSizeIterator<Item = &Open> {
        self.levels.iter().map(|l| &l.open)
    }

    /// Whether the menus were torn off.
    pub fn is_torn(&self) -> bool {
        self.torn
    }

    /// Whether a menu is being dragged by its title bar.
    pub fn is_dragging(&self) -> bool {
        self.grab.is_some()
    }

    /// Closes all menus.
    pub fn close(&mut self) {
        self.levels.clear();
        self.torn = false;
        self.grab = None;
    }

    /// Draws the open menus.
    pub fn draw(&self, canvas: &mut Canvas, font: &Font) {
        (0..self.levels.len()).for_each(|level| self.draw_level(level, canvas, font, (0, 0)));
    }

    /// Draws the menu `level` with `origin` as the canvas's top left: a
    /// menu in a window of its own draws at its frame's corner.
    pub fn draw_level(&self, level: usize, canvas: &mut Canvas, font: &Font, origin: (i32, i32)) {
        let Some(l) = self.levels.get(level) else {
            return;
        };
        let mut open = l.open.clone();
        open.shift(-origin.0, -origin.1);
        open.draw(canvas, font);
        if self.torn {
            open.draw_close_box(canvas);
        }
    }

    /// Opens the menu `root` at the pointer, closing any others.
    pub fn open(&mut self, root: &str, x: i32, y: i32, ctx: &MenuContext) -> MenuEvent {
        let Some(menu) = build(ctx, root) else {
            return MenuEvent::None;
        };
        self.root = root.into();
        self.torn = false;
        self.grab = None;
        self.levels = vec![Level {
            open: Open::new(menu, x, y, ctx.bounds, ctx.font),
            source: Submenu::Menu(root.into()),
            parent_item: None,
        }];
        MenuEvent::Redraw
    }

    /// A press while menus are open: runs an entry, opens a submenu,
    /// takes a menu by its title bar, or closes the menus when outside
    /// (Menu outside reopens the root there). Torn-off menus close by
    /// their close box and let presses outside through.
    pub fn press(&mut self, x: i32, y: i32, button: Button, ctx: &MenuContext) -> MenuEvent {
        if let Some(level) = self.title_at(x, y) {
            if self.torn && self.levels[level].open.close_box().contains(x, y) {
                self.close();
                return MenuEvent::Redraw;
            }
            self.grab = Some(Grab { level, x, y });
            return MenuEvent::None;
        }
        let Some((level, item)) = self.hit(x, y) else {
            if self.covers(x, y) {
                return MenuEvent::None;
            }
            if self.torn {
                return MenuEvent::Outside;
            }
            self.close();
            return match button {
                Button::Menu => self.open(&self.root.clone(), x, y, ctx),
                _ => MenuEvent::Redraw,
            };
        };
        let shown = &self.levels[level].open.menu.items[item];
        if shown.shaded {
            return MenuEvent::None;
        }
        let has_submenu = shown.submenu;
        let Some(entry) = self.entry(ctx, level, item) else {
            return MenuEvent::None;
        };
        match entry.command.clone() {
            Some(calls) => {
                let keep_open = button == Button::Adjust || self.torn;
                if !keep_open {
                    self.close();
                }
                MenuEvent::Run { calls, keep_open }
            }
            _ if has_submenu => self.open_submenu(level, item, ctx),
            _ => MenuEvent::None,
        }
    }

    /// Pointer motion: drags a menu held by its title bar, with its
    /// submenus; else highlights entries and cascades submenus when the
    /// pointer moves over an entry's arrow. Torn-off menus keep their
    /// submenus when the pointer moves on to other entries.
    pub fn motion(&mut self, x: i32, y: i32, ctx: &MenuContext) -> MenuEvent {
        if self.grab.is_some() {
            return self.drag(x, y, ctx.bounds);
        }
        let before = self.state();
        if let Some((level, item)) = self.hit(x, y) {
            self.levels[level].open.highlight = Some(item);
            let opened_here = self
                .levels
                .get(level + 1)
                .is_some_and(|l| l.parent_item == Some(item));
            if !opened_here && !self.torn {
                self.levels.truncate(level + 1);
            }
            let open = &self.levels[level].open;
            if open.menu.items[item].submenu && open.in_arrow(item, x) && !opened_here {
                self.open_submenu(level, item, ctx);
            }
        }
        if self.state() == before {
            MenuEvent::None
        } else {
            MenuEvent::Redraw
        }
    }

    /// The pointer was let go: a dragged menu stays where it is.
    pub fn release(&mut self) {
        self.grab = None;
    }

    /// Moves the held menu and its submenus with the pointer, the held
    /// one kept inside `bounds`; they are torn off from now on.
    fn drag(&mut self, x: i32, y: i32, bounds: Rect) -> MenuEvent {
        let Some(grab) = &mut self.grab else {
            return MenuEvent::None;
        };
        let frame = self.levels[grab.level].open.frame;
        let to_x = (frame.x + x - grab.x).clamp(bounds.x, (bounds.right() - frame.w).max(bounds.x));
        let to_y =
            (frame.y + y - grab.y).clamp(bounds.y, (bounds.bottom() - frame.h).max(bounds.y));
        let (dx, dy) = (to_x - frame.x, to_y - frame.y);
        grab.x += dx;
        grab.y += dy;
        if (dx, dy) == (0, 0) {
            return MenuEvent::None;
        }
        self.torn = true;
        for l in &mut self.levels[grab.level..] {
            l.open.shift(dx, dy);
        }
        MenuEvent::Redraw
    }

    /// Rebuilds the open menus in place, e.g. after an Adjust click
    /// changed what is ticked.
    pub fn refresh(&mut self, ctx: &MenuContext) {
        for level in &mut self.levels {
            if let Some(menu) = build_from(ctx, &level.source) {
                let (frame, highlight) = (level.open.frame, level.open.highlight);
                level.open = Open::at(menu, frame.x, frame.y, ctx.bounds, ctx.font);
                level.open.highlight = highlight;
            }
        }
    }

    /// What the highlighted entry of the innermost menu does, for the
    /// application to show like RISC OS interactive help.
    pub fn hover_help(&self, ctx: &MenuContext) -> Option<String> {
        let level = self
            .levels
            .iter()
            .rposition(|l| l.open.highlight.is_some())?;
        let item = self.levels[level].open.highlight?;
        let entry = self.entry(ctx, level, item)?;
        let unavailable = || "Not available in this version".to_string();
        Some(match (&entry.command, &entry.submenu) {
            (Some(calls), _) => ctx.host.help(calls).unwrap_or_else(unavailable),
            (_, Some(source)) => match lookup(ctx, source) {
                Some(def) => format!("Move right to open the {} menu", def.title),
                None => unavailable(),
            },
            _ => unavailable(),
        })
    }

    fn open_submenu(&mut self, level: usize, item: usize, ctx: &MenuContext) -> MenuEvent {
        let Some(source) = self.entry(ctx, level, item).and_then(|e| e.submenu) else {
            return MenuEvent::None;
        };
        let Some(menu) = build_from(ctx, &source) else {
            return MenuEvent::None;
        };
        let parent = &self.levels[level].open;
        let (x, y) = (parent.frame.right(), parent.items[item].y);
        let open = Open::at(menu, x, y, ctx.bounds, ctx.font);
        self.levels.truncate(level + 1);
        self.levels.push(Level {
            open,
            source,
            parent_item: Some(item),
        });
        MenuEvent::Redraw
    }

    fn entry(&self, ctx: &MenuContext, level: usize, item: usize) -> Option<Entry> {
        lookup(ctx, &self.levels[level].source)?
            .entries
            .get(item)
            .cloned()
    }

    fn hit(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        self.levels
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, l)| l.open.hit(x, y).map(|item| (i, item)))
    }

    /// The innermost menu whose title bar is under (`x`, `y`).
    fn title_at(&self, x: i32, y: i32) -> Option<usize> {
        self.levels.iter().rposition(|l| l.open.on_title(x, y))
    }

    fn covers(&self, x: i32, y: i32) -> bool {
        self.levels.iter().any(|l| l.open.frame.contains(x, y))
    }

    fn state(&self) -> Vec<(Option<usize>, Option<usize>)> {
        self.levels
            .iter()
            .map(|l| (l.parent_item, l.open.highlight))
            .collect()
    }
}

/// The menu `name` of the menus file as it currently looks.
pub fn build(ctx: &MenuContext, name: &str) -> Option<Menu> {
    build_from(ctx, &Submenu::Menu(name.into()))
}

fn build_from(ctx: &MenuContext, source: &Submenu) -> Option<Menu> {
    let def = lookup(ctx, source)?;
    let items = def.entries.iter().map(|e| item(ctx, e)).collect();
    Some(Menu {
        title: def.title.clone(),
        items,
    })
}

/// A menu from the menus file or from the application.
fn lookup<'c>(ctx: &MenuContext<'c>, source: &Submenu) -> Option<Cow<'c, MenuDef>> {
    match source {
        Submenu::Menu(name) => ctx.menus.get(name).map(Cow::Borrowed),
        Submenu::Dynamic(name) => ctx.host.dynamic(name).map(Cow::Owned),
    }
}

fn item(ctx: &MenuContext, e: &Entry) -> Item {
    let calls = e.command.as_deref();
    let opens = e.submenu.as_ref().is_some_and(|s| lookup(ctx, s).is_some());
    let shaded = match calls {
        Some(calls) => !ctx.host.known(calls),
        None => !opens,
    };
    Item {
        label: e.label.clone(),
        submenu: opens,
        separator_after: e.separator_after,
        ticked: calls.is_some_and(|c| ctx.host.ticked(c)),
        shaded,
        shortcut: calls.and_then(|c| ctx.host.shortcut(c)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "\
.App \"App\"
\t\"Misc\"\t\t> .Misc
\t\"Edit\"\t\t> .Edit
\t\"Lost\"\t\t> .Nowhere
\t\"Spell\"\t\tSPELL
\t\"Recent\"\t\t> RECENT
\t\"Gone\"\t\t> GONE
\t-
\t\"Quit\"\t\tQUIT

.Misc \"Misc\"
\t\"Delete\"\t> .Misc.Delete
\t\"Beep\"\t\tBEEP

.Misc.Delete \"Delete\"
\t\"Line\"\t\tDELLINE

.Edit \"Edit\"
\t\"Overwrite\"\tTOGGLEINSERT
";

    /// Knows every command but SPELL, ticks TOGGLEINSERT, binds QUIT to ^Q.
    struct Host;

    impl MenuHost for Host {
        fn known(&self, calls: &[Call]) -> bool {
            calls.iter().all(|c| c.name != "SPELL")
        }
        fn ticked(&self, calls: &[Call]) -> bool {
            calls.iter().any(|c| c.name == "TOGGLEINSERT")
        }
        fn shortcut(&self, calls: &[Call]) -> Option<String> {
            (calls[0].name == "QUIT").then(|| "^Q".into())
        }
        fn help(&self, calls: &[Call]) -> Option<String> {
            Some(format!("Runs {}", calls[0].name))
        }
        fn dynamic(&self, name: &str) -> Option<MenuDef> {
            (name == "RECENT").then(|| MenuDef {
                title: "Recent".into(),
                entries: vec![Entry {
                    label: "notes.txt".into(),
                    command: Some(vec![Call::new("OPEN").with("notes.txt")]),
                    submenu: None,
                    separator_after: false,
                }],
            })
        }
    }

    struct Fixture {
        menus: MenuSet,
        font: Font,
        popups: Popups,
    }

    impl Fixture {
        fn new() -> Self {
            let mut f = Fixture {
                menus: MenuSet::parse(SRC, &[]).expect("menus parse"),
                font: Font::spleen(),
                popups: Popups::default(),
            };
            f.with(|p, ctx| p.open("App", 200, 150, ctx));
            f
        }

        fn with<T>(&mut self, act: impl FnOnce(&mut Popups, &MenuContext) -> T) -> T {
            let ctx = MenuContext {
                menus: &self.menus,
                host: &Host,
                font: &self.font,
                bounds: Rect::new(0, 0, 1000, 800),
            };
            act(&mut self.popups, &ctx)
        }

        fn centre(&self, level: usize, label: &str) -> (i32, i32) {
            let open = &self.popups.levels[level].open;
            let i = open
                .menu
                .items
                .iter()
                .position(|it| it.label == label)
                .expect("entry exists");
            let r = open.items[i];
            (r.x + 10, r.y + r.h / 2)
        }

        fn arrow(&self, level: usize, label: &str) -> (i32, i32) {
            let (_, y) = self.centre(level, label);
            (self.popups.levels[level].open.items[0].right() - 3, y)
        }

        fn hover(&mut self, (x, y): (i32, i32)) -> MenuEvent {
            self.with(|p, ctx| p.motion(x, y, ctx))
        }

        fn press(&mut self, (x, y): (i32, i32), button: Button) -> MenuEvent {
            self.with(|p, ctx| p.press(x, y, button, ctx))
        }

        fn item(&self, level: usize, label: &str) -> &Item {
            let items = &self.popups.levels[level].open.menu.items;
            items
                .iter()
                .find(|i| i.label == label)
                .expect("entry exists")
        }
    }

    fn calls(src: &str) -> Vec<Call> {
        crate::command::parse(src).expect("valid command")
    }

    #[test]
    fn hovering_arrows_cascades() {
        let mut f = Fixture::new();
        let cases = [
            (f.centre(0, "Misc"), 1),
            (f.arrow(0, "Misc"), 2),
            (f.centre(0, "Edit"), 1),
            (f.arrow(0, "Edit"), 2),
        ];
        for (at, want) in cases {
            f.hover(at);
            assert_eq!(f.popups.levels.len(), want, "hover at {at:?}");
        }
        assert_eq!(f.popups.levels[1].open.menu.title, "Edit");
    }

    #[test]
    fn select_runs_and_closes_adjust_keeps_open() {
        let cases = [(Button::Select, false, false), (Button::Adjust, true, true)];
        for (button, keep_open, still_open) in cases {
            let mut f = Fixture::new();
            let misc = f.arrow(0, "Misc");
            f.hover(misc);
            let delete = f.centre(1, "Delete");
            assert_eq!(f.press(delete, Button::Select), MenuEvent::Redraw);
            assert_eq!(f.popups.levels.len(), 3, "clicking a submenu opens it");
            let line = f.centre(2, "Line");
            let want = MenuEvent::Run {
                calls: calls("DELLINE"),
                keep_open,
            };
            assert_eq!(f.press(line, button), want, "{button:?}");
            assert_eq!(f.popups.is_open(), still_open, "{button:?}");
        }
    }

    #[test]
    fn host_decides_shading_ticks_and_shortcuts() {
        let mut f = Fixture::new();
        let got: Vec<(&str, bool, Option<&str>)> = f.popups.levels[0]
            .open
            .menu
            .items
            .iter()
            .map(|i| (i.label.as_str(), i.shaded, i.shortcut.as_deref()))
            .collect();
        let want = [
            ("Misc", false, None),
            ("Edit", false, None),
            ("Lost", true, None),
            ("Spell", true, None),
            ("Recent", false, None),
            ("Gone", true, None),
            ("Quit", false, Some("^Q")),
        ];
        assert_eq!(got, want);
        let edit = f.arrow(0, "Edit");
        f.hover(edit);
        assert!(f.item(1, "Overwrite").ticked);
    }

    #[test]
    fn dynamic_menus_come_from_the_host() {
        let mut f = Fixture::new();
        let recent = f.arrow(0, "Recent");
        f.hover(recent);
        let title = f.popups.shown().nth(1).map(|o| o.menu.title.clone());
        assert_eq!(title.as_deref(), Some("Recent"));
        let entry = f.centre(1, "notes.txt");
        let want = MenuEvent::Run {
            calls: calls("OPEN \"notes.txt\""),
            keep_open: false,
        };
        assert_eq!(f.press(entry, Button::Select), want);
    }

    #[test]
    fn shaded_entries_do_nothing() {
        let mut f = Fixture::new();
        let spell = f.centre(0, "Spell");
        assert_eq!(f.press(spell, Button::Select), MenuEvent::None);
        assert!(f.popups.is_open());
    }

    #[test]
    fn hover_help_names_command_or_submenu() {
        let mut f = Fixture::new();
        let cases = [
            ("Quit", "Runs QUIT"),
            ("Misc", "Move right to open the Misc menu"),
            ("Lost", "Not available in this version"),
        ];
        for (label, want) in cases {
            let at = f.centre(0, label);
            f.hover(at);
            let help = f.with(|p, ctx| p.hover_help(ctx));
            assert_eq!(help.as_deref(), Some(want), "{label}");
        }
    }

    /// The root menu dragged by its title bar by (`dx`, `dy`).
    fn drag_root(f: &mut Fixture, dx: i32, dy: i32) -> MenuEvent {
        let frame = f.popups.levels[0].open.frame;
        let (x, y) = (frame.x + 4, frame.y + 4);
        assert_eq!(f.press((x, y), Button::Select), MenuEvent::None);
        let moved = f.hover((x + dx, y + dy));
        f.popups.release();
        moved
    }

    #[test]
    fn dragging_a_title_moves_the_menus_and_tears_them_off() {
        let mut f = Fixture::new();
        let misc = f.arrow(0, "Misc");
        f.hover(misc);
        let before: Vec<Rect> = f.popups.shown().map(|o| o.frame).collect();
        assert_eq!(drag_root(&mut f, 30, 40), MenuEvent::Redraw);
        let after: Vec<Rect> = f.popups.shown().map(|o| o.frame).collect();
        let moved: Vec<Rect> = before
            .iter()
            .map(|r| Rect::new(r.x + 30, r.y + 40, r.w, r.h))
            .collect();
        assert_eq!(after, moved, "submenus come along");
        assert!(f.popups.is_torn() && !f.popups.is_dragging());
    }

    #[test]
    fn drags_stop_at_the_bounds() {
        let mut f = Fixture::new();
        drag_root(&mut f, -5000, 5000);
        let frame = f.popups.levels[0].open.frame;
        assert_eq!((frame.x, frame.bottom()), (0, 800));
    }

    #[test]
    fn torn_menus_stay_open_let_presses_through_and_close_by_their_box() {
        let mut f = Fixture::new();
        drag_root(&mut f, 10, 10);
        let quit = f.centre(0, "Quit");
        let want = MenuEvent::Run {
            calls: calls("QUIT"),
            keep_open: true,
        };
        assert_eq!(f.press(quit, Button::Select), want);
        assert_eq!(f.press((5, 700), Button::Select), MenuEvent::Outside);
        assert!(f.popups.is_open());
        let close = f.popups.levels[0].open.close_box();
        assert_eq!(
            f.press((close.x + 2, close.y + 2), Button::Select),
            MenuEvent::Redraw
        );
        assert!(!f.popups.is_open() && !f.popups.is_torn());
    }

    #[test]
    fn torn_menus_keep_submenus_while_the_pointer_moves_on() {
        let mut f = Fixture::new();
        let misc = f.arrow(0, "Misc");
        f.hover(misc);
        drag_root(&mut f, 10, 10);
        let quit = f.centre(0, "Quit");
        f.hover(quit);
        assert_eq!(f.popups.levels.len(), 2);
        let edit = f.arrow(0, "Edit");
        f.hover(edit);
        assert_eq!(
            f.popups.levels[1].open.menu.title, "Edit",
            "arrows still cascade"
        );
    }

    #[test]
    fn outside_press_closes_menu_reopens() {
        let cases = [(Button::Select, false), (Button::Menu, true)];
        for (button, reopened) in cases {
            let mut f = Fixture::new();
            assert_eq!(f.press((5, 700), button), MenuEvent::Redraw);
            assert_eq!(f.popups.is_open(), reopened, "{button:?}");
        }
    }
}
