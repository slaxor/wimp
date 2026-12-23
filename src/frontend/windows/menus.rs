// SPDX-License-Identifier: GPL-3.0-only
//! The menus a view opens with [`crate::app::Action::Menu`], run here rather than
//! in the view, so they need not stay inside its window. Where the
//! platform places windows (the browser, X11) each menu is a window of
//! its own, free on the screen; under Wayland they are drawn over the
//! window they belong to. Either way they can be dragged by their title
//! bars, which tears them off (see [`Popups`]).

use std::rc::Rc;

use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, TouchPhase, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

use super::Windows;
use crate::app::View;
use crate::canvas::Rect;
use crate::frontend::keys::map_button;
use crate::frontend::touch::{Phase, Pointing, Touches};
use crate::frontend::{Surface, create_menu_window, platform, present};
use crate::input::Button;
use crate::popups::{MenuContext, MenuEvent, Popups};
use web_time::Instant;

/// The menus of one window.
pub(super) struct Menus {
    /// The number of the window whose view they belong to.
    owner: u64,
    popups: Popups,
    /// Whether each menu has a window of its own.
    floating: bool,
    /// One window per open menu, the root first, where they float.
    windows: Vec<MenuWindow>,
    /// The owner's content on the screen when the menus opened, in
    /// physical pixels: the menus' coordinates start there.
    origin: (i32, i32),
    scale: i32,
    /// Where the menus may go, in the owner's coordinates.
    bounds: Rect,
    /// The help last shown, so the view hears of changes only.
    help: Option<String>,
}

/// The window of one floating menu.
struct MenuWindow {
    window: Rc<Window>,
    surface: Surface,
    /// Where the menu is, in the owner's coordinates.
    frame: Rect,
    /// Where the pointer is, in the owner's coordinates.
    pointer: (i32, i32),
    /// The fingers on it, as buttons.
    touches: Touches,
}

/// `screen` in the coordinates of a window whose content starts at
/// `origin`, all scaled by `scale`; physical pixels in, logical out.
fn bounds_from(screen: Rect, origin: (i32, i32), scale: i32) -> Rect {
    Rect::new(
        (screen.x - origin.0).div_euclid(scale),
        (screen.y - origin.1).div_euclid(scale),
        screen.w / scale,
        screen.h / scale,
    )
}

/// Where a menu with `frame` in the owner's coordinates goes on the
/// screen, and how big it is, in physical pixels.
fn placed(
    frame: Rect,
    origin: (i32, i32),
    scale: i32,
) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
    let at = PhysicalPosition::new(origin.0 + frame.x * scale, origin.1 + frame.y * scale);
    let size = |d: i32| u32::try_from((d * scale).max(1)).unwrap_or(1);
    (at, PhysicalSize::new(size(frame.w), size(frame.h)))
}

impl Menus {
    /// The menus to draw over window `number`: its own, where they do
    /// not float.
    pub(super) fn overlay(&self, number: u64) -> Option<&Popups> {
        (self.owner == number && !self.floating).then_some(&self.popups)
    }
}

impl<V: View> Windows<V> {
    /// Opens the menu `root` of window `i`'s view at the pointer,
    /// closing any menus that are open.
    pub(super) fn open_menu(&mut self, event_loop: &ActiveEventLoop, i: usize, root: &str) {
        self.close_menus(event_loop);
        let origin = self.origin(i).map(|(x, y)| (x as i32, y as i32));
        let win = &self.wins[i];
        let scale = win.scale.max(1) as i32;
        let screen = platform::screen(&win.window);
        let floating = win.window.outer_position().is_ok();
        let (origin, bounds) = match (floating, origin, screen) {
            (true, Some(origin), Some(screen)) => (origin, bounds_from(screen, origin, scale)),
            _ => ((0, 0), Rect::new(0, 0, win.size.0, win.size.1)),
        };
        self.menus = Some(Menus {
            owner: win.number,
            popups: Popups::default(),
            floating: floating && bounds.w > 0,
            windows: Vec::new(),
            origin,
            scale,
            bounds,
            help: None,
        });
        let (x, y) = win.cursor;
        win.window.request_redraw();
        let event = self
            .with_popups(|popups, ctx| popups.open(root, x, y, ctx))
            .unwrap_or(MenuEvent::None);
        self.menu_event(event_loop, event);
    }

    /// Closes the menus; their view hears there is no help to show.
    pub(super) fn close_menus(&mut self, event_loop: &ActiveEventLoop) {
        let Some(menus) = self.menus.take() else {
            return;
        };
        menus
            .windows
            .iter()
            .for_each(|m| platform::remove(&m.window));
        if let Some(i) = self.index_of(menus.owner) {
            self.wins[i].window.request_redraw();
            let action = self.wins[i].view.menu_help(None);
            self.apply(event_loop, i, action);
        }
    }

    /// Window `number` went or shows another view: its menus go too,
    /// without a word to the view.
    pub(super) fn forget_menus(&mut self, number: u64) {
        if self.menus.as_ref().is_some_and(|m| m.owner == number)
            && let Some(menus) = self.menus.take()
        {
            menus
                .windows
                .iter()
                .for_each(|m| platform::remove(&m.window));
        }
    }

    /// A press on window `i` while menus are open: whether the menus
    /// took it. Floating menus close, unless torn off; over the window
    /// they take the press themselves.
    pub(super) fn menu_press(
        &mut self,
        event_loop: &ActiveEventLoop,
        i: usize,
        button: Button,
    ) -> bool {
        let Some(menus) = &self.menus else {
            return false;
        };
        let owns = self.wins[i].number == menus.owner;
        if menus.popups.is_torn() && (!owns || menus.floating) {
            return false;
        }
        if !owns || menus.floating {
            self.close_menus(event_loop);
            return owns && button != Button::Menu;
        }
        let (x, y) = self.wins[i].cursor;
        let event = self
            .with_popups(|popups, ctx| popups.press(x, y, button, ctx))
            .unwrap_or(MenuEvent::None);
        !self.menu_event(event_loop, event)
    }

    /// The pointer moved on window `i`: whether menus over it took the
    /// motion. Torn-off menus share it with the view.
    pub(super) fn menu_motion(&mut self, event_loop: &ActiveEventLoop, i: usize) -> bool {
        let Some(menus) = self.menus.as_ref().filter(|m| !m.floating) else {
            return false;
        };
        if self.wins[i].number != menus.owner {
            return false;
        }
        let took = !menus.popups.is_torn() || menus.popups.is_dragging();
        let (x, y) = self.wins[i].cursor;
        let event = self
            .with_popups(|popups, ctx| popups.motion(x, y, ctx))
            .unwrap_or(MenuEvent::None);
        self.menu_event(event_loop, event);
        took
    }

    /// A button came up: whether it ended the drag of a menu.
    pub(super) fn menu_release(&mut self) -> bool {
        match &mut self.menus {
            Some(menus) if menus.popups.is_dragging() => {
                menus.popups.release();
                true
            }
            _ => false,
        }
    }

    /// The menu level shown in window `id`, if it is a menu's.
    pub(super) fn menu_level(&self, id: WindowId) -> Option<usize> {
        let menus = self.menus.as_ref()?;
        menus.windows.iter().position(|m| m.window.id() == id)
    }

    /// What happened to the window of menu `level`.
    pub(super) fn menu_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        level: usize,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::RedrawRequested => self.draw_menu(event_loop, level),
            WindowEvent::CursorMoved { position, .. } => {
                self.on_menu(event_loop, level, Pointing::Move(position.x, position.y));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(button) = map_button(button) else {
                    return;
                };
                let pointing = match state {
                    ElementState::Pressed => Pointing::Press(button),
                    ElementState::Released => Pointing::Release(button),
                };
                self.on_menu(event_loop, level, pointing);
            }
            WindowEvent::Touch(touch) => {
                let phase = match touch.phase {
                    TouchPhase::Started => Phase::Down,
                    TouchPhase::Moved => Phase::Moved,
                    TouchPhase::Ended => Phase::Up,
                    TouchPhase::Cancelled => Phase::Cancelled,
                };
                let Some(menu) = self.menus.as_mut().and_then(|m| m.windows.get_mut(level)) else {
                    return;
                };
                let id = menu.window.id();
                let at = (touch.location.x, touch.location.y);
                for step in menu.touches.touch(touch.id, phase, at, Instant::now()) {
                    let Some(level) = self.menu_level(id) else {
                        return;
                    };
                    self.on_menu(event_loop, level, step);
                }
            }
            WindowEvent::CloseRequested => self.close_menus(event_loop),
            _ => {}
        }
    }

    /// The pointer did `step` on the window of menu `level`.
    fn on_menu(&mut self, event_loop: &ActiveEventLoop, level: usize, step: Pointing) {
        let Some(menus) = &mut self.menus else {
            return;
        };
        let scale = f64::from(menus.scale);
        let Some(menu) = menus.windows.get_mut(level) else {
            return;
        };
        if let Pointing::Move(x, y) = step {
            menu.pointer = (
                menu.frame.x + (x / scale) as i32,
                menu.frame.y + (y / scale) as i32,
            );
        }
        let (x, y) = menu.pointer;
        let event = match step {
            Pointing::Move(..) => self.with_popups(|popups, ctx| popups.motion(x, y, ctx)),
            Pointing::Press(button) => {
                self.with_popups(|popups, ctx| popups.press(x, y, button, ctx))
            }
            Pointing::Release(_) => {
                self.menu_release();
                return;
            }
            Pointing::Wheel(_) => return,
        };
        self.menu_event(event_loop, event.unwrap_or(MenuEvent::None));
    }

    /// Acts on what the menus reported; whether the press was outside
    /// them, for whatever is under the pointer.
    fn menu_event(&mut self, event_loop: &ActiveEventLoop, event: MenuEvent) -> bool {
        let chosen = match event {
            MenuEvent::Outside => return true,
            MenuEvent::None => None,
            MenuEvent::Redraw => {
                self.show_menus(event_loop);
                None
            }
            MenuEvent::Run { calls, keep_open } => Some((calls, keep_open)),
        };
        if let Some((calls, keep_open)) = chosen
            && let Some(i) = self.menus.as_ref().and_then(|m| self.index_of(m.owner))
        {
            let action = self.wins[i].view.menu_chosen(&calls);
            if keep_open {
                self.with_popups(|popups, ctx| popups.refresh(ctx));
            }
            self.show_menus(event_loop);
            self.apply(event_loop, i, action);
        }
        self.menu_help(event_loop);
        false
    }

    /// Puts the menus on the screen as they are now: their windows
    /// where they float, else their owner drawn again. Closed menus go.
    fn show_menus(&mut self, event_loop: &ActiveEventLoop) {
        let Some(menus) = &mut self.menus else {
            return;
        };
        if !menus.popups.is_open() {
            return self.close_menus(event_loop);
        }
        if !menus.floating {
            let owner = menus.owner;
            if let Some(i) = self.index_of(owner) {
                self.wins[i].window.request_redraw();
            }
            return;
        }
        let frames: Vec<Rect> = menus.popups.shown().map(|o| o.frame).collect();
        while menus.windows.len() > frames.len() {
            if let Some(gone) = menus.windows.pop() {
                platform::remove(&gone.window);
            }
        }
        for (level, &frame) in frames.iter().enumerate() {
            let (at, size) = placed(frame, menus.origin, menus.scale);
            match menus.windows.get_mut(level) {
                Some(menu) => {
                    if menu.frame != frame {
                        menu.window.set_outer_position(at);
                        let _ = menu.window.request_inner_size(size);
                        menu.frame = frame;
                    }
                    menu.window.request_redraw();
                }
                None => match create_menu_window(event_loop, at, size) {
                    Ok((window, surface)) => menus.windows.push(MenuWindow {
                        window,
                        surface,
                        frame,
                        pointer: (frame.x, frame.y),
                        touches: Touches::default(),
                    }),
                    Err(e) => {
                        self.fail(event_loop, e);
                        return;
                    }
                },
            }
        }
        self.raise_menus();
    }

    /// Puts the menus' windows above every other, the root lowest.
    pub(super) fn raise_menus(&self) {
        if let Some(menus) = &self.menus {
            menus
                .windows
                .iter()
                .for_each(|m| platform::raise(&m.window));
        }
    }

    /// Draws the window of menu `level`.
    fn draw_menu(&mut self, event_loop: &ActiveEventLoop, level: usize) {
        let Some(menus) = &mut self.menus else {
            return;
        };
        let Some(i) = self.wins.iter().position(|w| w.number == menus.owner) else {
            return;
        };
        let Some(ctx) = self.wins[i].view.menus() else {
            return;
        };
        let Menus {
            popups,
            windows,
            scale,
            ..
        } = menus;
        let Some(menu) = windows.get_mut(level) else {
            return;
        };
        let origin = (menu.frame.x, menu.frame.y);
        let scale = u32::try_from(*scale).unwrap_or(1);
        if let Err(e) = present(&menu.window, &mut menu.surface, scale, |canvas| {
            popups.draw_level(level, canvas, ctx.font, origin);
        }) {
            self.fail(event_loop, e);
        }
    }

    /// The menus' owner hears what the entry under the pointer does,
    /// when that changed.
    fn menu_help(&mut self, event_loop: &ActiveEventLoop) {
        let Some(help) = self.with_popups(|popups, ctx| popups.hover_help(ctx)) else {
            return;
        };
        let Some(menus) = &mut self.menus else {
            return;
        };
        if menus.help == help {
            return;
        }
        menus.help.clone_from(&help);
        let owner = menus.owner;
        if let Some(i) = self.index_of(owner) {
            let action = self.wins[i].view.menu_help(help);
            self.apply(event_loop, i, action);
        }
    }

    /// Runs `act` on the menus with their owner's context, widened to
    /// where the menus may go.
    fn with_popups<T>(&mut self, act: impl FnOnce(&mut Popups, &MenuContext) -> T) -> Option<T> {
        let menus = self.menus.as_mut()?;
        let i = self.wins.iter().position(|w| w.number == menus.owner)?;
        let mut ctx = self.wins[i].view.menus()?;
        ctx.bounds = menus.bounds;
        Some(act(&mut menus.popups, &ctx))
    }

    fn index_of(&self, number: u64) -> Option<usize> {
        self.wins.iter().position(|w| w.number == number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_in_a_windows_coordinates() {
        let screen = Rect::new(0, 0, 1920, 1080);
        let cases = [
            ((0, 0), 1, Rect::new(0, 0, 1920, 1080)),
            ((100, 50), 1, Rect::new(-100, -50, 1920, 1080)),
            ((100, 50), 2, Rect::new(-50, -25, 960, 540)),
            ((101, 51), 2, Rect::new(-51, -26, 960, 540)),
        ];
        for (origin, scale, want) in cases {
            assert_eq!(
                bounds_from(screen, origin, scale),
                want,
                "{origin:?} x{scale}"
            );
        }
    }

    #[test]
    fn menus_go_where_their_frames_say() {
        let cases = [
            (Rect::new(10, 20, 100, 50), (0, 0), 1, (10, 20), (100, 50)),
            (
                Rect::new(10, 20, 100, 50),
                (300, 200),
                1,
                (310, 220),
                (100, 50),
            ),
            (
                Rect::new(-10, 20, 100, 50),
                (300, 200),
                2,
                (280, 240),
                (200, 100),
            ),
        ];
        for (frame, origin, scale, at, size) in cases {
            let (got_at, got_size) = placed(frame, origin, scale);
            assert_eq!(
                ((got_at.x, got_at.y), (got_size.width, got_size.height)),
                (at, size),
                "{frame:?} from {origin:?} x{scale}"
            );
        }
    }
}
