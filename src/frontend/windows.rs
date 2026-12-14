//! The windows of an application: one per [`View`], created, drawn and
//! fed with input here, and changed as the views' [`Action`]s ask.

use std::error::Error;
use std::rc::Rc;

use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::ModifiersState;
use winit::window::{Fullscreen, ResizeDirection, Window, WindowId};

use super::keys::{Click, map_button, map_key, wheel_lines};
use super::resize::ResizeDrag;
use super::sway::Sway;
use super::{Surface, create_window, integer_scale, present, report, window_below};
use crate::app::{Action, View};
use crate::input::{Button, Input};

/// One open window and the view it shows.
struct Win<V> {
    number: u64,
    window: Rc<Window>,
    surface: Surface,
    title: String,
    view: V,
    scale: u32,
    cursor: (i32, i32),
    pointer: PhysicalPosition<f64>,
    resizing: Option<ResizeDrag>,
    focused_at: u64,
}

/// The event loop's handler: the windows and what they share.
pub(super) struct Windows<V> {
    app: String,
    size: (u32, u32),
    pending: Vec<V>,
    wins: Vec<Win<V>>,
    opened: u64,
    focus_clock: u64,
    sway: Option<Sway>,
    mods: ModifiersState,
    last_click: Option<Click>,
    /// What ended the program early, if anything did.
    pub(super) error: Option<Box<dyn Error>>,
}

impl<V: View> Windows<V> {
    pub(super) fn new(app: &str, size: (u32, u32), views: Vec<V>) -> Windows<V> {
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
            error: None,
        }
    }

    fn handle(&mut self, event_loop: &ActiveEventLoop, i: usize, input: Input) {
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
                self.wins.remove(i);
                if self.wins.is_empty() {
                    event_loop.exit();
                }
                Ok(())
            }
            Action::ToggleSize => {
                let full = window.fullscreen().is_none();
                window.set_fullscreen(full.then_some(Fullscreen::Borderless(None)));
                Ok(())
            }
            Action::Move => window.drag_window().map_err(Into::into),
            Action::ResizeDrag => {
                self.resize_drag(i);
                Ok(())
            }
            Action::Back => {
                self.wins[i].focused_at = 0;
                let stamps: Vec<u64> = self.wins.iter().map(|w| w.focused_at).collect();
                match window_below(&stamps, i) {
                    Some(j) => self.focus(j),
                    None => Err(format!("No other {} window to bring forward", self.app).into()),
                }
            }
            Action::NextWindow => self.focus((i + 1) % self.wins.len()),
            Action::Open(view) => {
                self.open(event_loop, *view);
                Ok(())
            }
        };
        if let Err(e) = result
            && let Some(win) = self.wins.get_mut(i)
        {
            win.view.report(e.to_string());
            win.window.request_redraw();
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

    fn open(&mut self, event_loop: &ActiveEventLoop, mut view: V) {
        let title = view.title();
        match create_window(event_loop, &self.app, &title, self.size) {
            Ok((window, surface)) => {
                let scale = integer_scale(window.scale_factor());
                let size = window.inner_size();
                view.handle(Input::Resize {
                    w: (size.width / scale) as i32,
                    h: (size.height / scale) as i32,
                });
                self.opened += 1;
                self.wins.push(Win {
                    number: self.opened,
                    window,
                    surface,
                    title,
                    view,
                    scale,
                    cursor: (0, 0),
                    pointer: PhysicalPosition::default(),
                    resizing: None,
                    focused_at: 0,
                });
            }
            Err(e) => self.fail(event_loop, e),
        }
    }

    /// A press, followed by a [`Input::Repeat`] when it continues a
    /// double or triple click.
    fn press(&mut self, event_loop: &ActiveEventLoop, i: usize, button: Button) {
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

    fn redraw(&mut self, event_loop: &ActiveEventLoop, i: usize) {
        let win = &mut self.wins[i];
        let view = &win.view;
        if let Err(e) = present(&win.window, &mut win.surface, win.scale, |canvas| {
            view.draw(canvas);
        }) {
            return self.fail(event_loop, e);
        }
        let title = win.view.title();
        if title != win.title {
            win.window.set_title(&title);
            win.title = title;
        }
    }

    fn focused(&mut self, i: usize, focused: bool) {
        let win = &mut self.wins[i];
        if !focused {
            return;
        }
        self.focus_clock += 1;
        win.focused_at = self.focus_clock;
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

impl<V: View> ApplicationHandler for Windows<V> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        for view in std::mem::take(&mut self.pending) {
            self.open(event_loop, view);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(i) = self.index(id) else {
            return;
        };
        let win = &mut self.wins[i];
        let input = match event {
            WindowEvent::CloseRequested => Input::CloseRequest,
            WindowEvent::RedrawRequested => return self.redraw(event_loop, i),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                win.scale = integer_scale(scale_factor);
                return;
            }
            WindowEvent::Resized(size) => Input::Resize {
                w: (size.width / win.scale) as i32,
                h: (size.height / win.scale) as i32,
            },
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                let (shift, ctrl) = (self.mods.shift_key(), self.mods.control_key());
                let action = win.view.modifiers(shift, ctrl);
                return self.apply(event_loop, i, action);
            }
            WindowEvent::CursorMoved { position, .. } => {
                win.pointer = position;
                if let Some(drag) = win.resizing {
                    let _ = win
                        .window
                        .request_inner_size(drag.size_at(position, win.scale));
                }
                let s = f64::from(win.scale);
                win.cursor = ((position.x / s) as i32, (position.y / s) as i32);
                Input::Motion {
                    x: win.cursor.0,
                    y: win.cursor.1,
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(button) = map_button(button) else {
                    return;
                };
                if state == ElementState::Pressed {
                    return self.press(event_loop, i, button);
                }
                win.resizing = None;
                Input::Release { button }
            }
            WindowEvent::MouseWheel { delta, .. } => Input::Wheel(wheel_lines(delta)),
            WindowEvent::Focused(focused) => {
                self.focused(i, focused);
                Input::Focus(focused)
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                for input in map_key(&event, self.mods) {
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
