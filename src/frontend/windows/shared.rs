// SPDX-License-Identifier: GPL-3.0-only
//! The windows in a shared session (see [`crate::share`]): the
//! connection to the relay, and [`Sharing`] between it and the windows.
//! A connection that is lost is tried again, sooner at first; a guest's
//! windows from the host close with it, and what the host lent it.

use std::path::Path;

use web_time::{Duration, Instant};
use winit::event_loop::ActiveEventLoop;

use super::Windows;
use crate::app::View;
use crate::frontend::session::Place;
use crate::frontend::sharing::{Current, Effect, Sharing, Standing};
use crate::frontend::{Net, Role, platform, report};
use crate::share::Spot;

const FIRST_WAIT: Duration = Duration::from_secs(3);
const LAST_WAIT: Duration = Duration::from_secs(30);

/// This browser's shared session.
pub(super) struct Shared {
    pub role: Role,
    connection: Option<Connection>,
    /// Numbers connections, so that news from an old one is ignored.
    links: u64,
    retry_at: Option<Instant>,
    wait: Duration,
    /// Another tab of this browser hosts the session.
    elsewhere: bool,
}

struct Connection {
    number: u64,
    link: platform::Link,
    sharing: Sharing,
    open: bool,
    guests: u32,
}

impl Default for Shared {
    fn default() -> Shared {
        Shared {
            role: Role::Alone,
            connection: None,
            links: 0,
            retry_at: None,
            wait: Duration::ZERO,
            elsewhere: false,
        }
    }
}

impl Shared {
    pub fn is_connected(&self) -> bool {
        self.connection.as_ref().is_some_and(|c| c.open)
    }

    pub fn retry_at(&self) -> Option<Instant> {
        self.retry_at
    }

    pub fn retry_due(&self, now: Instant) -> bool {
        self.retry_at.is_some_and(|at| at <= now)
    }

    fn standing(&self) -> Standing {
        let open = self.connection.as_ref().filter(|c| c.open);
        match (&self.role, open) {
            (Role::Alone, _) => Standing::Alone,
            (Role::Owner(_), Some(c)) => Standing::Hosting { guests: c.guests },
            (Role::Owner(_), None) if self.elsewhere => Standing::HostElsewhere,
            (Role::Owner(_), None) => Standing::HostWaiting,
            (Role::Guest(_), Some(_)) => Standing::Guest,
            (Role::Guest(_), None) => Standing::GuestWaiting,
        }
    }
}

impl<V: View> Windows<V> {
    /// Connects to the relay as the role says: as host or as a guest.
    pub(super) fn connect(&mut self) {
        self.shared.retry_at = None;
        let (id, proof, key) = match &self.shared.role {
            Role::Alone => return,
            Role::Owner(owner) => (owner.id(), Some(owner.proof()), owner.key.clone()),
            Role::Guest(guest) => (guest.id.clone(), None, guest.key.clone()),
        };
        let hosting = proof.is_some();
        self.shared.elsewhere = hosting && !platform::may_host(&self.app, &id);
        if self.shared.elsewhere {
            self.show_status();
            return;
        }
        self.shared.links += 1;
        let number = self.shared.links;
        match platform::connect(&self.app, &id, proof, number) {
            Ok(link) => {
                let nonce = Box::new(platform::nonce);
                let sharing = if hosting {
                    Sharing::host(key, nonce)
                } else {
                    Sharing::guest(key, nonce)
                };
                self.shared.connection = Some(Connection {
                    number,
                    link,
                    sharing,
                    open: false,
                    guests: 0,
                });
            }
            Err(e) => {
                report(&format!("{}: sharing: {e}", self.app));
                self.retry_later();
            }
        }
        self.show_status();
    }

    /// The page's Share controls started (`on`) or stopped sharing.
    pub(super) fn share_switched(&mut self, on: bool) {
        if matches!(self.shared.role, Role::Guest(_)) {
            return;
        }
        self.shared.connection = None;
        self.shared.retry_at = None;
        self.shared.wait = Duration::ZERO;
        self.shared.role = match platform::owner() {
            Some(owner) if on => Role::Owner(owner),
            _ => Role::Alone,
        };
        self.connect();
        self.show_status();
    }

    /// News from connection `link`.
    pub(super) fn net(&mut self, event_loop: &ActiveEventLoop, link: u64, net: Net) {
        let Some(connection) = self.shared.connection.as_mut().filter(|c| c.number == link) else {
            return;
        };
        match net {
            Net::Open => {
                connection.open = true;
                self.shared.wait = Duration::ZERO;
                self.flush();
                self.touch(event_loop);
            }
            Net::Data(data) => {
                if platform::debugging("share") {
                    let what = connection.sharing.describe(&data);
                    platform::debug(&format!("{}: sharing: heard {what}", self.app));
                }
                let wins = &self.wins;
                let effects = connection.sharing.received(&data, |window| {
                    let win = wins.iter().find(|w| w.remote == Some(window))?;
                    win.view.snapshot()
                });
                for effect in effects {
                    self.effect(event_loop, effect);
                }
                self.flush();
            }
            Net::Joined => connection.guests += 1,
            Net::Left => connection.guests = connection.guests.saturating_sub(1),
            Net::Closed => self.lost(event_loop),
        }
        self.show_status();
    }

    /// The windows as they are now go to the session.
    pub(super) fn share(&mut self) {
        let Some(connection) = self.shared.connection.as_mut().filter(|c| c.open) else {
            return;
        };
        let hosting = connection.sharing.is_host();
        if hosting {
            connection.sharing.offer(platform::lent_mounts());
        }
        let current: Vec<Current> = self
            .wins
            .iter()
            .filter_map(|w| {
                let window = if hosting { w.number } else { w.remote? };
                let place = Place::of(&w.window)?;
                Some(Current {
                    window,
                    spot: Spot {
                        x: place.x,
                        y: place.y,
                        w: place.w,
                        h: place.h,
                    },
                    snapshot: w.view.snapshot()?,
                })
            })
            .collect();
        connection.sharing.tick(&current);
        self.flush();
    }

    /// Window `i` is closed here; on a guest's page the host closes it
    /// too, and its changes on the way no longer open it again.
    pub(super) fn dismiss(&mut self, i: usize) {
        if let (Some(window), Some(connection)) =
            (self.wins[i].remote, self.shared.connection.as_mut())
        {
            connection.sharing.dismissed(window);
            self.flush();
        }
    }

    fn effect(&mut self, event_loop: &ActiveEventLoop, effect: Effect) {
        match effect {
            Effect::Take { window, snapshot } => {
                if let Some(i) = self.wins.iter().position(|w| w.number == window) {
                    self.absorb(event_loop, i, &snapshot);
                    self.done(i, window);
                }
            }
            Effect::Show {
                window,
                spot,
                snapshot,
            } => {
                let shown = match self.wins.iter().position(|w| w.remote == Some(window)) {
                    Some(i) => {
                        self.absorb(event_loop, i, &snapshot);
                        Some(i)
                    }
                    None => self.open_remote(event_loop, window, spot, &snapshot),
                };
                if let Some(i) = shown {
                    self.done(i, window);
                }
            }
            Effect::Close { window } => {
                if let Some(i) = self.wins.iter().position(|w| w.remote == Some(window)) {
                    self.close(event_loop, i);
                }
            }
            Effect::Opened { snapshot } => {
                if let Some(view) = self.restore.as_mut().and_then(|restore| restore(&snapshot)) {
                    self.open_here(event_loop, view, None);
                    self.share();
                }
            }
            Effect::Shut { window } => {
                if let Some(i) = self.wins.iter().position(|w| w.number == window) {
                    self.close(event_loop, i);
                    self.share();
                }
            }
            Effect::Lend { peer, id, dir } => {
                let grant = platform::lend(&dir);
                if let Some(connection) = &mut self.shared.connection {
                    connection.sharing.answer(peer, id, grant);
                }
            }
            Effect::Offered(mounts) => self.borrow(event_loop, mounts),
            Effect::Granted(grant) => {
                let dir = platform::granted(grant);
                self.arrived(event_loop, &dir, Vec::new());
            }
        }
    }

    /// The lock to host came: this tab, waiting for it, connects.
    pub(super) fn may_host(&mut self) {
        if self.shared.elsewhere && self.shared.connection.is_none() {
            self.connect();
        }
    }

    /// Guest in a session: `view`'s window goes to the host to open,
    /// for everyone; whether it went.
    pub(super) fn opened_at_host(&mut self, view: &V) -> bool {
        let Some(connection) = self.shared.connection.as_mut().filter(|c| c.open) else {
            return false;
        };
        if !connection.sharing.welcomed() {
            return false;
        }
        let Some(snapshot) = view.snapshot() else {
            return false;
        };
        connection.sharing.open(snapshot);
        self.flush();
        true
    }

    /// Guest: what the store asked the host for goes out.
    pub(super) fn ask_lent(&mut self) {
        let Some(connection) = self.shared.connection.as_mut().filter(|c| c.open) else {
            return;
        };
        if connection.sharing.is_host() {
            return;
        }
        for dir in platform::take_asks() {
            connection.sharing.ask(dir);
        }
        self.flush();
    }

    /// Guest: the host lends `mounts` now; the windows on the top and on
    /// what was or is lent look again.
    fn borrow(&mut self, event_loop: &ActiveEventLoop, mounts: Vec<(String, crate::share::Mode)>) {
        let before = platform::borrowed();
        platform::borrow(mounts.clone());
        let tops = before.into_iter().chain(mounts).map(|(name, _)| name);
        self.arrived(event_loop, Path::new("/"), Vec::new());
        for name in tops {
            self.arrived(event_loop, &Path::new("/").join(name), Vec::new());
        }
    }

    /// Tells sharing what window `i` shows now.
    fn done(&mut self, i: usize, window: u64) {
        let snapshot = self.wins[i].view.snapshot().unwrap_or_default();
        if let Some(connection) = &mut self.shared.connection {
            connection.sharing.done(window, snapshot);
        }
    }

    /// A window for the host's window `window`, where the host has it.
    fn open_remote(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: u64,
        spot: Spot,
        snapshot: &[u8],
    ) -> Option<usize> {
        let view = self.restore.as_mut()?(snapshot)?;
        let place = Place {
            x: spot.x,
            y: spot.y,
            w: spot.w,
            h: spot.h,
            z: None,
        };
        let i = self.open_here(event_loop, view, Some(place))?;
        self.wins[i].remote = Some(window);
        Some(i)
    }

    /// Window `i` shows `snapshot`, unless it does already: taken in by
    /// its view, or a view made from it.
    fn absorb(&mut self, event_loop: &ActiveEventLoop, i: usize, snapshot: &[u8]) {
        if self.wins[i].view.snapshot().as_deref() == Some(snapshot) {
            return;
        }
        if self.wins[i].view.absorb(snapshot) {
            self.wins[i].window.request_redraw();
            return;
        }
        if let Some(view) = self.restore.as_mut().and_then(|restore| restore(snapshot)) {
            self.replace(event_loop, i, view);
        }
    }

    fn flush(&mut self) {
        if let Some(connection) = &mut self.shared.connection {
            let outbox: Vec<Vec<u8>> = connection.sharing.outbox.drain(..).collect();
            for data in outbox {
                if platform::debugging("share") {
                    let what = connection.sharing.describe(&data);
                    platform::debug(&format!("{}: sharing: sent {what}", self.app));
                }
                connection.link.send(&data);
            }
        }
    }

    /// The connection is gone: a guest's windows from the host close,
    /// and it is tried again later.
    fn lost(&mut self, event_loop: &ActiveEventLoop) {
        self.shared.connection = None;
        if matches!(self.shared.role, Role::Guest(_)) {
            while let Some(i) = self.wins.iter().position(|w| w.remote.is_some()) {
                self.close(event_loop, i);
            }
            self.borrow(event_loop, Vec::new());
        }
        self.retry_later();
    }

    fn retry_later(&mut self) {
        let wait = (self.shared.wait * 2).clamp(FIRST_WAIT, LAST_WAIT);
        self.shared.wait = wait;
        self.shared.retry_at = Some(Instant::now() + wait);
    }

    fn show_status(&self) {
        platform::share_status(&self.app, &self.shared.standing().token());
    }
}
