// SPDX-License-Identifier: GPL-3.0-only
//! The windows of an application: one per [`View`], created, drawn and
//! fed with input here, and changed as the views' [`Action`]s ask. In
//! the browser they are also kept across reloads and shared (see
//! `shared`).

mod menus;
mod shared;

use std::error::Error;
use std::path::Path;
use std::rc::Rc;

use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::ModifiersState;
use winit::window::{Fullscreen, ResizeDirection, Window, WindowId};

use super::keys::{Click, map_button, map_key, wheel_lines};
use super::resize::ResizeDrag;
use super::session::{DELAY, Kept, Place, Session};
use super::sway::Sway;
use super::touch::{Phase, Pointing, Touches};
use super::{
    Role, Surface, Wake, create_window, integer_scale, platform, present, report, window_below,
};
use crate::app::{Action, View};
use crate::input::{Button, Input};
use crate::keymap::{Key, Stroke};

/// Turns a snapshot into a view (see [`View::snapshot`]).
pub(super) type Restore<V> = Box<dyn FnMut(&[u8]) -> Option<V>>;

/// One open window and the view it shows.
struct Win<V> {
    number: u64,
    window: Rc<Window>,
    surface: Surface,
    title: String,
    view: V,
    scale: u32,
    /// The size the view was last told, in logical pixels.
    size: (i32, i32),
    cursor: (i32, i32),
    pointer: PhysicalPosition<f64>,
    resizing: Option<ResizeDrag>,
    /// Where the pointer was in the window when a move by hand started.
    moving: Option<PhysicalPosition<f64>>,
    focused_at: u64,
    /// On a guest's page: the host's number for the window it shows.
    remote: Option<u64>,
    /// The fingers on the window, as buttons.
    touches: Touches,
}

impl<V: View> Win<V> {
    /// The pointer is at `position` in the window: a drag of the window
    /// or its size follows it; the view hears where, in its pixels.
    fn pointer_at(&mut self, position: PhysicalPosition<f64>) -> Input {
        self.pointer = position;
        if let (Some(from), Ok(at)) = (self.moving, self.window.outer_position()) {
            let to = PhysicalPosition::new(
                f64::from(at.x) + position.x - from.x,
                f64::from(at.y) + position.y - from.y,
            );
            self.window.set_outer_position(to);
        }
        if let Some(drag) = self.resizing {
            let _ = self
                .window
                .request_inner_size(drag.size_at(position, self.scale));
        }
        let s = f64::from(self.scale);
        self.cursor = ((position.x / s) as i32, (position.y / s) as i32);
        Input::Motion {
            x: self.cursor.0,
            y: self.cursor.1,
        }
    }

    /// Tells the view the window's size in logical pixels, if that
    /// changed since it was last told.
    fn fit(&mut self) -> Action<V> {
        let size = self.window.inner_size();
        let logical = (
            (size.width / self.scale) as i32,
            (size.height / self.scale) as i32,
        );
        if logical == self.size {
            return Action::None;
        }
        self.size = logical;
        let input = Input::Resize {
            w: logical.0,
            h: logical.1,
        };
        crate::crash::note(self.number, input);
        self.view.handle(input)
    }
}

/// The event loop's handler: the windows and what they share.
pub(super) struct Windows<V> {
    app: String,
    size: (u32, u32),
    /// The windows to open at the start, and where if they were kept.
    pending: Vec<(V, Option<Place>)>,
    wins: Vec<Win<V>>,
    opened: u64,
    focus_clock: u64,
    sway: Option<Sway>,
    mods: ModifiersState,
    last_click: Option<Click>,
    /// The view of the last window closed, where the application runs on
    /// without windows: it makes the next one on a [`Wake::Launch`].
    idle: Option<V>,
    /// Where the windows are kept across reloads, if they are.
    session: Option<Session>,
    /// Turns snapshots into views, for restoring and sharing.
    restore: Option<Restore<V>>,
    /// When the windows are next kept and shared, if something changed.
    due: Option<Instant>,
    /// The shared session, if there is one.
    shared: shared::Shared,
    /// The menus open, if any.
    menus: Option<menus::Menus>,
    /// Whether the event loop runs: windows can be opened.
    started: bool,
    /// What ended the program early, if anything did.
    pub(super) error: Option<Box<dyn Error>>,
}

impl<V: View> Windows<V> {
    pub(super) fn new(app: &str, size: (u32, u32), views: Vec<(V, Option<Place>)>) -> Windows<V> {
        Windows {
            app: app.into(),
            size,
            pending: views,
            wins: Vec::new(),
            opened: 0,
            focus_clock: 0,
            sway: Sway::from_env(app),
            mods: ModifiersState::empty(),
            last_click: None,
            idle: None,
            session: None,
            restore: None,
            due: None,
            shared: shared::Shared::default(),
            menus: None,
            started: false,
            error: None,
        }
    }

    /// Starts without windows, `view` ready to make the first one asked
    /// for (a new window, a file to open).
    pub(super) fn waiting_with(mut self, view: Option<V>) -> Windows<V> {
        self.idle = view;
        self
    }

    /// Keeps the windows in `session`, shares them as `role` says, and
    /// makes views from snapshots with `restore`.
    pub(super) fn keeping(
        mut self,
        session: Option<Session>,
        role: Role,
        restore: Restore<V>,
    ) -> Windows<V> {
        self.session = session;
        self.shared.role = role;
        self.restore = Some(restore);
        self
    }

    fn handle(&mut self, event_loop: &ActiveEventLoop, i: usize, input: Input) {
        crate::crash::note(self.wins[i].number, input);
        let action = self.wins[i].view.handle(input);
        self.apply(event_loop, i, action);
    }

    fn apply(&mut self, event_loop: &ActiveEventLoop, i: usize, action: Action<V>) {
        let window = Rc::clone(&self.wins[i].window);
        let result: Result<(), Box<dyn Error>> = match action {
            Action::None => Ok(()),
            Action::Redraw => {
                window.request_redraw();
                Ok(())
            }
            Action::RedrawAll => {
                self.wins.iter().for_each(|w| w.window.request_redraw());
                Ok(())
            }
            Action::Close => {
                self.dismiss(i);
                self.close(event_loop, i);
                Ok(())
            }
            Action::ToggleSize => {
                let full = window.fullscreen().is_none();
                window.set_fullscreen(full.then_some(Fullscreen::Borderless(None)));
                Ok(())
            }
            Action::Move => {
                self.move_drag(i);
                Ok(())
            }
            Action::ResizeDrag => {
                self.resize_drag(i);
                Ok(())
            }
            Action::Back => {
                self.wins[i].focused_at = 0;
                let lowered = platform::lower(&window);
                let stamps: Vec<u64> = self.wins.iter().map(|w| w.focused_at).collect();
                match window_below(&stamps, i) {
                    Some(j) => self.focus(j),
                    None if lowered => Ok(()),
                    None => Err(format!("No other {} window to bring forward", self.app).into()),
                }
            }
            Action::NextWindow => self.focus((i + 1) % self.wins.len()),
            Action::Open(view) => {
                self.open(event_loop, *view, None);
                Ok(())
            }
            Action::Replace(view) => {
                self.replace(event_loop, i, *view);
                Ok(())
            }
            Action::Menu(root) => {
                self.open_menu(event_loop, i, &root);
                Ok(())
            }
        };
        if let Err(e) = result
            && let Some(win) = self.wins.get_mut(i)
        {
            win.view.report(e.to_string());
            win.window.request_redraw();
        }
        self.touch(event_loop);
    }

    /// Window `i` shows `view` from now on, which learns its size and
    /// whether it has the focus.
    fn replace(&mut self, event_loop: &ActiveEventLoop, i: usize, view: V) {
        self.forget_menus(self.wins[i].number);
        let win = &mut self.wins[i];
        win.view = view;
        win.size = (0, 0);
        let resized = win.fit();
        let focus = Input::Focus(win.window.has_focus());
        let action = resized.and(win.view.handle(focus));
        win.window.request_redraw();
        self.apply(event_loop, i, action);
    }

    /// Takes window `i` off the screen. The application ends with its
    /// last window, unless it runs on without (in the browser).
    fn close(&mut self, event_loop: &ActiveEventLoop, i: usize) {
        self.forget_menus(self.wins[i].number);
        let closed = self.wins.remove(i);
        platform::remove(&closed.window);
        if self.wins.is_empty() {
            if platform::RUNS_WITHOUT_WINDOWS {
                self.idle = Some(closed.view);
            } else {
                event_loop.exit();
            }
        }
    }

    /// Something may have changed: the windows are kept and shared soon.
    fn touch(&mut self, event_loop: &ActiveEventLoop) {
        if self.session.is_some() || self.shared.is_connected() {
            let due = *self.due.get_or_insert_with(|| Instant::now() + DELAY);
            event_loop.set_control_flow(ControlFlow::WaitUntil(due));
        }
    }

    /// Writes the windows down, the frontmost last: where the platform
    /// keeps no stack, it comes back in front for being opened last.
    fn keep(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let mut wins: Vec<&Win<V>> = self.wins.iter().collect();
        wins.sort_by_key(|w| w.focused_at);
        let kept: Vec<Kept> = wins
            .into_iter()
            .filter_map(|w| {
                Some(Kept {
                    place: Place::of(&w.window)?,
                    snapshot: w.view.snapshot()?,
                })
            })
            .collect();
        session.save(&kept);
    }

    /// A new window from the view that was used last, or from the last
    /// one closed.
    fn launch(&mut self, event_loop: &ActiveEventLoop) {
        let last = self.wins.iter_mut().max_by_key(|w| w.focused_at);
        let new = match last {
            Some(win) => win.view.new_window(),
            None => self.idle.as_mut().and_then(View::new_window),
        };
        match new {
            Some(view) => {
                self.open(event_loop, view, None);
                self.touch(event_loop);
            }
            None => report(&format!("{} opens no new windows", self.app)),
        }
    }

    /// Has the view used last open `path`: in its window, if new and
    /// empty, else in another. Without windows, the last one closed
    /// opens it, or the first still to open.
    fn open_file(&mut self, event_loop: &ActiveEventLoop, path: &Path) {
        let last = (0..self.wins.len()).max_by_key(|&i| self.wins[i].focused_at);
        if let Some(i) = last {
            let action = self.wins[i].view.open_file(path);
            if action == Action::None {
                return self.opens_no_files();
            }
            return self.apply(event_loop, i, action);
        }
        let view = match (&mut self.idle, self.pending.first_mut()) {
            (Some(view), _) | (None, Some((view, _))) => view,
            (None, None) => return self.opens_no_files(),
        };
        match view.open_file(path) {
            Action::Open(new) => self.pending.push((*new, None)),
            Action::Replace(new) if self.idle.is_none() => self.pending[0].0 = *new,
            Action::Replace(new) => self.pending.push((*new, None)),
            _ => return self.opens_no_files(),
        }
        self.idle = None;
        if self.started {
            for (view, place) in std::mem::take(&mut self.pending) {
                self.open(event_loop, view, place);
            }
        }
        self.touch(event_loop);
    }

    /// Every view hears of the files in `dir`; the one used last of what
    /// went wrong.
    fn arrived(&mut self, event_loop: &ActiveEventLoop, dir: &Path, problems: Vec<String>) {
        let last = (0..self.wins.len()).max_by_key(|&i| self.wins[i].focused_at);
        if let (Some(i), false) = (last, problems.is_empty()) {
            self.wins[i].view.report(problems.join("; "));
        }
        for i in (0..self.wins.len()).rev() {
            let action = self.wins[i].view.files_arrived(dir);
            self.apply(event_loop, i, action);
        }
        if let Some(i) = last.filter(|&i| i < self.wins.len()) {
            self.wins[i].window.request_redraw();
        }
    }

    /// The window with the keyboard pastes, as if Ctrl-V were pressed.
    fn paste(&mut self, event_loop: &ActiveEventLoop, shift: bool) {
        let focused = (0..self.wins.len()).find(|&i| platform::has_focus(&self.wins[i].window));
        if let Some(i) = focused {
            let ctrl_v = Stroke {
                key: Key::Char('v'),
                shift,
                ctrl: true,
            };
            self.handle(event_loop, i, Input::Key(ctrl_v));
        }
    }

    fn opens_no_files(&self) {
        report(&format!(
            "{} opens no files from other applications",
            self.app
        ));
    }

    /// Moves by the window manager if it can, else by following the
    /// pointer (in the browser).
    fn move_drag(&mut self, i: usize) {
        let win = &mut self.wins[i];
        if win.window.drag_window().is_err() {
            win.moving = Some(win.pointer);
        }
    }

    /// Resizes by the window manager if it can, else by following the
    /// pointer (see [`ResizeDrag`]).
    fn resize_drag(&mut self, i: usize) {
        let win = &mut self.wins[i];
        if win
            .window
            .drag_resize_window(ResizeDirection::SouthEast)
            .is_err()
        {
            win.resizing = Some(ResizeDrag {
                from: win.pointer,
                size: win.window.inner_size(),
            });
        }
    }

    /// The pointer was let go outside window `i`: over another window of
    /// the application, the frontmost there takes the drop.
    fn drop_elsewhere(&mut self, event_loop: &ActiveEventLoop, i: usize) {
        let win = &self.wins[i];
        let size = win.window.inner_size();
        let (px, py) = (win.pointer.x, win.pointer.y);
        let inside = (0.0..f64::from(size.width)).contains(&px)
            && (0.0..f64::from(size.height)).contains(&py);
        let Some(from) = (!inside).then(|| self.origin(i)).flatten() else {
            return;
        };
        let at = (from.0 + px, from.1 + py);
        let target = (0..self.wins.len())
            .filter(|&j| j != i)
            .filter_map(|j| Some((j, self.origin(j)?)))
            .filter(|&(j, origin)| {
                let size = self.wins[j].window.inner_size();
                (0.0..f64::from(size.width)).contains(&(at.0 - origin.0))
                    && (0.0..f64::from(size.height)).contains(&(at.1 - origin.1))
            })
            .max_by_key(|&(j, _)| {
                let win = &self.wins[j];
                (platform::stacking(&win.window), win.focused_at)
            });
        let Some((j, origin)) = target else {
            return;
        };
        let scale = f64::from(self.wins[j].scale);
        let (x, y) = (
            ((at.0 - origin.0) / scale) as i32,
            ((at.1 - origin.1) / scale) as i32,
        );
        let (source, dest) = two(&mut self.wins, i, j);
        let action = dest.view.drop_from(&mut source.view, x, y);
        self.apply(event_loop, j, action);
    }

    /// Where window `i`'s content is on the screen, in physical pixels:
    /// from winit, or under sway from sway, as Wayland keeps it secret.
    fn origin(&self, i: usize) -> Option<(f64, f64)> {
        let win = &self.wins[i];
        if let Ok(at) = win.window.inner_position() {
            return Some((f64::from(at.x), f64::from(at.y)));
        }
        let (x, y) = self.sway.as_ref()?.origin(win.number).ok()?;
        let factor = win.window.scale_factor();
        Some((f64::from(x) * factor, f64::from(y) * factor))
    }

    fn focus(&self, j: usize) -> Result<(), Box<dyn Error>> {
        let win = &self.wins[j];
        match &self.sway {
            Some(sway) => sway.focus(win.number).map_err(Into::into),
            None => {
                win.window.focus_window();
                Ok(())
            }
        }
    }

    /// Opens a window on `view`; on a guest's page in a session the host
    /// opens it, for everyone, and it comes back as one of the host's.
    fn open(
        &mut self,
        event_loop: &ActiveEventLoop,
        view: V,
        place: Option<Place>,
    ) -> Option<usize> {
        if self.opened_at_host(&view) {
            return None;
        }
        self.open_here(event_loop, view, place)
    }

    /// Opens a window for `view`, at `place` if given; its index.
    fn open_here(
        &mut self,
        event_loop: &ActiveEventLoop,
        view: V,
        place: Option<Place>,
    ) -> Option<usize> {
        let title = view.title();
        let size = place.map_or(self.size, |p| (p.w, p.h));
        match create_window(event_loop, &self.app, &title, size) {
            Ok((window, surface)) => {
                self.opened += 1;
                let mut win = Win {
                    number: self.opened,
                    scale: integer_scale(window.scale_factor()),
                    window,
                    surface,
                    title,
                    view,
                    size: (0, 0),
                    cursor: (0, 0),
                    pointer: PhysicalPosition::default(),
                    resizing: None,
                    moving: None,
                    focused_at: 0,
                    remote: None,
                    touches: Touches::default(),
                };
                match place {
                    Some(place) => platform::place_at(&win.window, place),
                    None => platform::place(&win.window),
                }
                win.fit();
                self.wins.push(win);
                Some(self.wins.len() - 1)
            }
            Err(e) => {
                self.fail(event_loop, e);
                None
            }
        }
    }

    /// A press, followed by a [`Input::Repeat`] when it continues a
    /// double or triple click.
    /// Button `button` of window `i` came up: a drag of the window or its
    /// size ends, or a drag of the view's drops, maybe elsewhere.
    fn release(&mut self, event_loop: &ActiveEventLoop, i: usize, button: Button) {
        if self.menu_release() {
            return;
        }
        let win = &mut self.wins[i];
        let id = win.window.id();
        let dragging = win.resizing.is_none() && win.moving.is_none();
        win.resizing = None;
        win.moving = None;
        if dragging {
            self.drop_elsewhere(event_loop, i);
        }
        if let Some(i) = self.index(id) {
            self.handle(event_loop, i, Input::Release { button });
        }
    }

    /// The window focused last takes `typed`, which came from elsewhere
    /// than its keyboard events: a soft keyboard.
    fn typed(&mut self, event_loop: &ActiveEventLoop, typed: Vec<Input>) {
        let Some(id) = self
            .wins
            .iter()
            .max_by_key(|w| w.focused_at)
            .map(|w| w.window.id())
        else {
            return;
        };
        for input in typed {
            if let Some(i) = self.index(id) {
                self.handle(event_loop, i, input);
            }
        }
    }

    /// Does what fingers on window `id` meant, as the mouse would have.
    fn point(&mut self, event_loop: &ActiveEventLoop, id: WindowId, pointing: Vec<Pointing>) {
        for step in pointing {
            let Some(i) = self.index(id) else {
                return;
            };
            match step {
                Pointing::Move(x, y) => {
                    let input = self.wins[i].pointer_at(PhysicalPosition::new(x, y));
                    if !self.menu_motion(event_loop, i) {
                        self.handle(event_loop, i, input);
                    }
                }
                Pointing::Press(button) => self.press(event_loop, i, button),
                Pointing::Release(button) => self.release(event_loop, i, button),
                Pointing::Wheel(lines) => self.handle(event_loop, i, Input::Wheel(lines)),
            }
        }
    }

    /// The fingers held still long enough by `now`.
    fn held(&mut self, event_loop: &ActiveEventLoop, now: Instant) {
        let due: Vec<WindowId> = self
            .wins
            .iter()
            .filter(|w| w.touches.deadline().is_some_and(|at| at <= now))
            .map(|w| w.window.id())
            .collect();
        for id in due {
            if let Some(i) = self.index(id) {
                let pointing = self.wins[i].touches.tick(now);
                self.point(event_loop, id, pointing);
            }
        }
    }

    fn press(&mut self, event_loop: &ActiveEventLoop, i: usize, button: Button) {
        platform::raise(&self.wins[i].window);
        self.raise_menus();
        if self.menu_press(event_loop, i, button) {
            return;
        }
        let (id, (x, y)) = (self.wins[i].window.id(), self.wins[i].cursor);
        let click = Click::after(self.last_click.as_ref(), id, (x, y), button);
        let count = click.count;
        self.last_click = Some(click);
        self.handle(event_loop, i, Input::Press { x, y, button });
        if count > 1
            && let Some(i) = self.index(id)
        {
            self.handle(event_loop, i, Input::Repeat { x, y, count });
        }
    }

    /// Draws window `i`. The system may ask for drawing before it reports
    /// a new size, so the view learns the size first: a view laid out
    /// for the old size draws past the buffer.
    fn redraw(&mut self, event_loop: &ActiveEventLoop, i: usize) {
        let win = &mut self.wins[i];
        let action = win.fit();
        let view = &win.view;
        let over = self
            .menus
            .as_ref()
            .and_then(|m| m.overlay(win.number))
            .zip(view.menus());
        if let Err(e) = present(&win.window, &mut win.surface, win.scale, |canvas| {
            view.draw(canvas);
            if let Some((popups, ctx)) = over {
                popups.draw(canvas, ctx.font);
            }
        }) {
            return self.fail(event_loop, e);
        }
        let title = win.view.title();
        if title != win.title {
            win.window.set_title(&title);
            win.title = title;
        }
        if action != Action::Redraw {
            self.apply(event_loop, i, action);
        }
    }

    fn focused(&mut self, i: usize, focused: bool) {
        let win = &mut self.wins[i];
        if !focused {
            return;
        }
        self.focus_clock += 1;
        win.focused_at = self.focus_clock;
        platform::note_focus(&self.app);
        if let Some(sway) = &self.sway
            && let Err(e) = sway.mark_focused(win.number)
        {
            report(&format!("{}: {e}", self.app));
        }
    }

    fn index(&self, id: WindowId) -> Option<usize> {
        self.wins.iter().position(|w| w.window.id() == id)
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, e: Box<dyn Error>) {
        report(&format!("{}: {e}", self.app));
        self.error = Some(e);
        event_loop.exit();
    }
}

impl<V: View> ApplicationHandler<Wake> for Windows<V> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.started = true;
        for (view, place) in std::mem::take(&mut self.pending) {
            self.open(event_loop, view, place);
        }
        self.connect();
    }

    /// Keeps and shares the windows when that is due, connects again
    /// when that is.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.ask_lent();
        let now = Instant::now();
        if self.due.is_some_and(|due| due <= now) {
            self.due = None;
            self.keep();
            self.share();
        }
        if self.shared.retry_due(now) {
            self.connect();
        }
        self.held(event_loop, now);
        let holds = self.wins.iter().filter_map(|w| w.touches.deadline());
        let next = [self.due, self.shared.retry_at()]
            .into_iter()
            .flatten()
            .chain(holds)
            .min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        match wake {
            Wake::Views => {
                for i in (0..self.wins.len()).rev() {
                    let action = self.wins[i].view.woken();
                    self.apply(event_loop, i, action);
                }
            }
            Wake::Launch => self.launch(event_loop),
            Wake::Open(path) => self.open_file(event_loop, &path),
            Wake::Arrived(dir, problems) => self.arrived(event_loop, &dir, problems),
            Wake::Uploading(path, done, total) => {
                for i in (0..self.wins.len()).rev() {
                    let action = self.wins[i].view.uploading(&path, done, total);
                    self.apply(event_loop, i, action);
                }
            }
            Wake::Share(on) => self.share_switched(on),
            Wake::Net(link, net) => self.net(event_loop, link, net),
            Wake::Paste(shift) => self.paste(event_loop, shift),
            Wake::MayHost => self.may_host(),
            Wake::Typed(typed) => self.typed(event_loop, typed),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(level) = self.menu_level(id) {
            return self.menu_window_event(event_loop, level, event);
        }
        let Some(i) = self.index(id) else {
            return;
        };
        let win = &mut self.wins[i];
        let input = match event {
            WindowEvent::CloseRequested => Input::CloseRequest,
            WindowEvent::RedrawRequested => return self.redraw(event_loop, i),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                win.scale = integer_scale(scale_factor);
                let action = win.fit();
                return self.apply(event_loop, i, action);
            }
            WindowEvent::Resized(_) => {
                let action = win.fit();
                return self.apply(event_loop, i, action);
            }
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                let (shift, ctrl) = (self.mods.shift_key(), self.mods.control_key());
                let action = win.view.modifiers(shift, ctrl);
                return self.apply(event_loop, i, action);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let input = win.pointer_at(position);
                if self.menu_motion(event_loop, i) {
                    return;
                }
                input
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(button) = map_button(button) else {
                    return;
                };
                if state == ElementState::Pressed {
                    return self.press(event_loop, i, button);
                }
                return self.release(event_loop, i, button);
            }
            WindowEvent::Touch(touch) => {
                let phase = match touch.phase {
                    TouchPhase::Started => Phase::Down,
                    TouchPhase::Moved => Phase::Moved,
                    TouchPhase::Ended => Phase::Up,
                    TouchPhase::Cancelled => Phase::Cancelled,
                };
                let at = (touch.location.x, touch.location.y);
                let pointing = win.touches.touch(touch.id, phase, at, Instant::now());
                return self.point(event_loop, id, pointing);
            }
            WindowEvent::MouseWheel { delta, .. } => Input::Wheel(wheel_lines(delta)),
            WindowEvent::Focused(focused) => {
                self.focused(i, focused);
                Input::Focus(focused)
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                for input in map_key(&event, self.mods) {
                    if self.menus.is_some() && input == Input::Key(Stroke::plain(Key::Escape)) {
                        self.close_menus(event_loop);
                        continue;
                    }
                    if let Some(i) = self.index(id) {
                        self.handle(event_loop, i, input);
                    }
                }
                return;
            }
            _ => return,
        };
        self.handle(event_loop, i, input);
    }
}

/// Elements `i` and `j` of `items`, both mutable; `i` and `j` differ.
fn two<T>(items: &mut [T], i: usize, j: usize) -> (&mut T, &mut T) {
    if i < j {
        let (low, high) = items.split_at_mut(j);
        (&mut low[i], &mut high[0])
    } else {
        let (low, high) = items.split_at_mut(i);
        (&mut high[0], &mut low[j])
    }
}

#[cfg(test)]
mod tests {
    use super::two;

    #[test]
    fn two_elements_either_way() {
        let cases = [(0, 2, ('a', 'c')), (2, 0, ('c', 'a')), (1, 2, ('b', 'c'))];
        for (i, j, want) in cases {
            let mut items = ['a', 'b', 'c'];
            let (a, b) = two(&mut items, i, j);
            assert_eq!((*a, *b), want, "{i} {j}");
        }
    }
}
