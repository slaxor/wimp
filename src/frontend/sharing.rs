// SPDX-License-Identifier: GPL-3.0-only
//! This browser's part in a shared session (see [`crate::share`]). The
//! host sends every window when it changed and takes in the guests'
//! edits; a guest shows the host's windows and sends its edits back.
//! Without I/O: what goes out collects in [`Sharing::outbox`], what the
//! windows must do comes back as [`Effect`]s.
//!
//! A guest's own edits win over what it hears meanwhile: a window it
//! changed is left alone until the host's echo of that change arrives,
//! and an echo of an older edit is ignored.
//!
//! The host also offers the mounts it lends; a guest asks for their
//! directories and gets them granted (see [`crate::share::Grant`]).

use std::collections::{BTreeMap, HashMap};

use crate::share::{Grant, Key, Message, Mode, Spot, frame, unframe};

/// One of this browser's windows, as sharing sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Current {
    /// The host's number for it.
    pub window: u64,
    pub spot: Spot,
    pub snapshot: Vec<u8>,
}

/// What the windows have to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Effect {
    /// Host: take a guest's edit into this window.
    Take { window: u64, snapshot: Vec<u8> },
    /// Guest: show the host's window like this, opening it if need be.
    Show {
        window: u64,
        spot: Spot,
        snapshot: Vec<u8>,
    },
    /// Guest: the host closed this window.
    Close { window: u64 },
    /// Host: a guest opened a window showing `snapshot`; open it here.
    Opened { snapshot: Vec<u8> },
    /// Host: a guest closed this window; close it here.
    Shut { window: u64 },
    /// Host: a guest asks for this directory; answer with
    /// [`Sharing::answer`].
    Lend { peer: u32, id: u32, dir: String },
    /// Guest: the host lends these mounts now.
    Offered(Vec<(String, Mode)>),
    /// Guest: the host's answer to [`Sharing::ask`].
    Granted(Grant),
}

pub(super) struct Sharing {
    key: Key,
    nonce: Box<dyn FnMut() -> [u8; 12]>,
    side: Side,
    /// What is to be sent to the relay, in order.
    pub outbox: Vec<Vec<u8>>,
}

enum Side {
    Host(Host),
    Guest(Guest),
}

#[derive(Default)]
struct Host {
    /// Every window as the guests last heard of it.
    sent: BTreeMap<u64, Sent>,
    /// Edits taken but not yet reported back: guest and edit number.
    taking: HashMap<u64, (u32, u32)>,
    /// The window's snapshot right after a guest's edit, and whose.
    made: HashMap<u64, (u32, u32, Vec<u8>)>,
    /// The mounts the guests last heard were lent.
    offered: Vec<(String, Mode)>,
}

#[derive(Clone)]
struct Sent {
    spot: Spot,
    by: u32,
    edit: u32,
    snapshot: Vec<u8>,
}

#[derive(Default)]
struct Guest {
    /// This guest's number at the relay, once welcomed.
    me: Option<u32>,
    shown: HashMap<u64, Shown>,
    /// Counts the questions asked.
    asked: u32,
}

#[derive(Default)]
struct Shown {
    /// The window's snapshot when it last matched the host's or was sent.
    baseline: Vec<u8>,
    edits: u32,
    /// The edit whose echo is awaited.
    pending: Option<u32>,
    /// Closed here: the host's changes no longer open it.
    dismissed: bool,
}

impl Sharing {
    /// The host's side, sealing with `key` and nonces from `nonce`.
    pub fn host(key: Key, nonce: Box<dyn FnMut() -> [u8; 12]>) -> Sharing {
        Sharing::new(key, nonce, Side::Host(Host::default()))
    }

    /// A guest's side; it asks the host for the windows at once.
    pub fn guest(key: Key, nonce: Box<dyn FnMut() -> [u8; 12]>) -> Sharing {
        let mut sharing = Sharing::new(key, nonce, Side::Guest(Guest::default()));
        let hello = sharing.seal(&Message::Hello);
        sharing.outbox.push(hello);
        sharing
    }

    fn new(key: Key, nonce: Box<dyn FnMut() -> [u8; 12]>, side: Side) -> Sharing {
        Sharing {
            key,
            nonce,
            side,
            outbox: Vec::new(),
        }
    }

    pub fn is_host(&self) -> bool {
        matches!(self.side, Side::Host(_))
    }

    fn seal(&mut self, message: &Message) -> Vec<u8> {
        self.key.seal((self.nonce)(), &message.encode())
    }

    /// What came from the relay. `current` gives a guest's own snapshot
    /// of a shown window, if it is open.
    pub fn received(
        &mut self,
        data: &[u8],
        current: impl Fn(u64) -> Option<Vec<u8>>,
    ) -> Vec<Effect> {
        let (peer, sealed) = match self.side {
            Side::Host(_) => match unframe(data) {
                Some(framed) => framed,
                None => return Vec::new(),
            },
            Side::Guest(_) => (0, data),
        };
        let Some(message) = self.key.open(sealed).and_then(|m| Message::decode(&m)) else {
            return Vec::new();
        };
        match self.side {
            Side::Host(_) => self.host_heard(peer, message),
            Side::Guest(_) => self.guest_heard(message, current),
        }
    }

    fn host_heard(&mut self, peer: u32, message: Message) -> Vec<Effect> {
        let Side::Host(host) = &mut self.side else {
            return Vec::new();
        };
        match message {
            Message::Hello => {
                let windows: Vec<Message> = host
                    .sent
                    .iter()
                    .map(|(&window, s)| window_message(window, s))
                    .collect();
                let offer = (!host.offered.is_empty()).then(|| Message::Offer {
                    mounts: host.offered.clone(),
                });
                for message in [Message::Welcome { guest: peer }]
                    .into_iter()
                    .chain(offer)
                    .chain(windows)
                {
                    let sealed = self.seal(&message);
                    self.outbox.push(frame(peer, &sealed));
                }
                Vec::new()
            }
            Message::Edit {
                window,
                edit,
                snapshot,
            } if host.sent.contains_key(&window) => {
                host.taking.insert(window, (peer, edit));
                vec![Effect::Take { window, snapshot }]
            }
            Message::Ask { id, dir } => vec![Effect::Lend { peer, id, dir }],
            Message::Open { snapshot } => vec![Effect::Opened { snapshot }],
            Message::Shut { window } if host.sent.contains_key(&window) => {
                vec![Effect::Shut { window }]
            }
            _ => Vec::new(),
        }
    }

    fn guest_heard(
        &mut self,
        message: Message,
        current: impl Fn(u64) -> Option<Vec<u8>>,
    ) -> Vec<Effect> {
        let Side::Guest(guest) = &mut self.side else {
            return Vec::new();
        };
        match message {
            Message::Welcome { guest: me } => {
                guest.me = Some(me);
                Vec::new()
            }
            Message::Window {
                window,
                spot,
                by,
                edit,
                snapshot,
            } => {
                let me = guest.me;
                let shown = guest.shown.entry(window).or_default();
                if shown.dismissed {
                    return Vec::new();
                }
                if let Some(pending) = shown.pending {
                    if Some(by) != me || edit < pending {
                        return Vec::new();
                    }
                    shown.pending = None;
                }
                let changed_here = current(window).is_some_and(|c| c != shown.baseline);
                if changed_here {
                    return Vec::new();
                }
                vec![Effect::Show {
                    window,
                    spot,
                    snapshot,
                }]
            }
            Message::Closed { window } => {
                guest.shown.remove(&window);
                vec![Effect::Close { window }]
            }
            Message::Offer { mounts } => vec![Effect::Offered(mounts)],
            Message::Grant { grant, .. } => vec![Effect::Granted(grant)],
            _ => Vec::new(),
        }
    }

    /// The window shows `snapshot` now, after a [`Effect::Take`] or an
    /// [`Effect::Show`].
    pub fn done(&mut self, window: u64, snapshot: Vec<u8>) {
        match &mut self.side {
            Side::Host(host) => {
                if let Some((peer, edit)) = host.taking.remove(&window) {
                    host.made.insert(window, (peer, edit, snapshot));
                }
            }
            Side::Guest(guest) => guest.shown.entry(window).or_default().baseline = snapshot,
        }
    }

    /// Host: lends `mounts` now; guests hear of it if that changed.
    pub fn offer(&mut self, mounts: Vec<(String, Mode)>) {
        let Side::Host(host) = &mut self.side else {
            return;
        };
        if host.offered == mounts {
            return;
        }
        host.offered.clone_from(&mounts);
        let sealed = self.seal(&Message::Offer { mounts });
        self.outbox.push(frame(0, &sealed));
    }

    /// Host: `grant` answers the question `id` of guest `peer`.
    pub fn answer(&mut self, peer: u32, id: u32, grant: Grant) {
        if self.is_host() {
            let sealed = self.seal(&Message::Grant { id, grant });
            self.outbox.push(frame(peer, &sealed));
        }
    }

    /// What `wire`, sent or received here, says, in a line: for a log.
    pub fn describe(&self, wire: &[u8]) -> String {
        let (peer, sealed) = match self.side {
            Side::Host(_) => match unframe(wire) {
                Some((peer, sealed)) => (Some(peer), sealed),
                None => return format!("{} bytes, no frame", wire.len()),
            },
            Side::Guest(_) => (None, wire),
        };
        let message = self.key.open(sealed).and_then(|m| Message::decode(&m));
        let what = message.map_or_else(
            || format!("{} bytes, not for this key", wire.len()),
            |m| m.summary(),
        );
        match peer {
            Some(0) => format!("all: {what}"),
            Some(peer) => format!("guest {peer}: {what}"),
            None => what,
        }
    }

    /// Guest: whether the host hears it, once it welcomed this guest.
    pub fn welcomed(&self) -> bool {
        matches!(&self.side, Side::Guest(guest) if guest.me.is_some())
    }

    /// Guest: asks the host to open a window that shows `snapshot`, for
    /// everyone; it comes back as the host's.
    pub fn open(&mut self, snapshot: Vec<u8>) {
        if self.welcomed() {
            let sealed = self.seal(&Message::Open { snapshot });
            self.outbox.push(sealed);
        }
    }

    /// Guest: asks the host for the directory `dir` of a lent mount.
    pub fn ask(&mut self, dir: String) {
        let Side::Guest(guest) = &mut self.side else {
            return;
        };
        guest.asked += 1;
        let id = guest.asked;
        let sealed = self.seal(&Message::Ask { id, dir });
        self.outbox.push(sealed);
    }

    /// A guest closed one of the host's windows here: the host closes
    /// it too, and what it sends of the window meanwhile is ignored.
    pub fn dismissed(&mut self, window: u64) {
        let Side::Guest(guest) = &mut self.side else {
            return;
        };
        guest.shown.entry(window).or_default().dismissed = true;
        if self.welcomed() {
            let sealed = self.seal(&Message::Shut { window });
            self.outbox.push(sealed);
        }
    }

    /// The windows as they are now: what changed goes out.
    pub fn tick(&mut self, windows: &[Current]) {
        let messages = match &mut self.side {
            Side::Host(host) => host.changes(windows),
            Side::Guest(guest) => guest.edits(windows),
        };
        for (peer, message) in messages {
            let sealed = self.seal(&message);
            let wire = if self.is_host() {
                frame(peer, &sealed)
            } else {
                sealed
            };
            self.outbox.push(wire);
        }
    }
}

impl Host {
    /// New and changed windows for all guests, and closed ones. A window
    /// that took a guest's edit goes out even if it shows what it did, as
    /// the answer that guest waits for.
    fn changes(&mut self, windows: &[Current]) -> Vec<(u32, Message)> {
        let mut out = Vec::new();
        for c in windows {
            let answer = match self.made.get(&c.window) {
                Some((by, edit, after)) if *after == c.snapshot => Some((*by, *edit)),
                _ => None,
            };
            let unchanged = self.sent.get(&c.window).is_some_and(|s| {
                s.snapshot == c.snapshot && answer.is_none_or(|a| a == (s.by, s.edit))
            });
            if unchanged {
                continue;
            }
            let (by, edit) = answer.unwrap_or((0, 0));
            let sent = Sent {
                spot: c.spot,
                by,
                edit,
                snapshot: c.snapshot.clone(),
            };
            out.push((0, window_message(c.window, &sent)));
            self.sent.insert(c.window, sent);
        }
        let closed: Vec<u64> = self
            .sent
            .keys()
            .filter(|w| !windows.iter().any(|c| c.window == **w))
            .copied()
            .collect();
        for window in closed {
            self.sent.remove(&window);
            self.made.remove(&window);
            out.push((0, Message::Closed { window }));
        }
        out
    }
}

impl Guest {
    /// Edits of the host's windows made here since they last matched.
    fn edits(&mut self, windows: &[Current]) -> Vec<(u32, Message)> {
        let mut out = Vec::new();
        for c in windows {
            let Some(shown) = self.shown.get_mut(&c.window) else {
                continue;
            };
            if shown.dismissed || shown.baseline == c.snapshot {
                continue;
            }
            shown.edits += 1;
            shown.pending = Some(shown.edits);
            shown.baseline = c.snapshot.clone();
            let edit = Message::Edit {
                window: c.window,
                edit: shown.edits,
                snapshot: c.snapshot.clone(),
            };
            out.push((0, edit));
        }
        out
    }
}

fn window_message(window: u64, sent: &Sent) -> Message {
    Message::Window {
        window,
        spot: sent.spot,
        by: sent.by,
        edit: sent.edit,
        snapshot: sent.snapshot.clone(),
    }
}

/// One application's part in the session, for the page's status line,
/// which all applications on the page share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Standing {
    Alone,
    Hosting {
        guests: u32,
    },
    HostWaiting,
    /// Another tab of this browser hosts; this one waits until it stops.
    HostElsewhere,
    Guest,
    GuestWaiting,
}

impl Standing {
    /// The standing as kept on the page, e.g. `hosting 2`.
    pub fn token(self) -> String {
        match self {
            Standing::Alone => "alone".into(),
            Standing::Hosting { guests } => format!("hosting {guests}"),
            Standing::HostWaiting => "relay".into(),
            Standing::HostElsewhere => "elsewhere".into(),
            Standing::Guest => "guest".into(),
            Standing::GuestWaiting => "waiting".into(),
        }
    }

    #[cfg_attr(
        all(not(target_arch = "wasm32"), not(test)),
        expect(dead_code, reason = "only the page has a status line")
    )]
    fn parse(token: &str) -> Option<Standing> {
        Some(match token {
            "alone" => Standing::Alone,
            "relay" => Standing::HostWaiting,
            "elsewhere" => Standing::HostElsewhere,
            "guest" => Standing::Guest,
            "waiting" => Standing::GuestWaiting,
            _ => Standing::Hosting {
                guests: token.strip_prefix("hosting ")?.parse().ok()?,
            },
        })
    }
}

/// What the status line says for the standings of the page's
/// applications: the best of them, the most guests any host has.
#[cfg_attr(
    all(not(target_arch = "wasm32"), not(test)),
    expect(dead_code, reason = "only the page has a status line")
)]
pub(super) fn summary<'a>(tokens: impl IntoIterator<Item = &'a str>) -> String {
    let standings: Vec<Standing> = tokens.into_iter().filter_map(Standing::parse).collect();
    let guests = standings
        .iter()
        .filter_map(|s| match s {
            Standing::Hosting { guests } => Some(*guests),
            _ => None,
        })
        .max();
    let has = |standing: Standing| standings.contains(&standing);
    match guests {
        Some(0) => "Shared, no guests yet".into(),
        Some(1) => "Shared with 1 guest".into(),
        Some(n) => format!("Shared with {n} guests"),
        None if has(Standing::HostWaiting) => "Shared, waiting for the relay".into(),
        None if has(Standing::HostElsewhere) => "Shared from another tab".into(),
        None if has(Standing::Guest) => "In a shared session".into(),
        None if has(Standing::GuestWaiting) => "Waiting for the owner to share".into(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::share::Owner;

    const SPOT: Spot = Spot {
        x: 8,
        y: 40,
        w: 640,
        h: 480,
    };

    fn counter() -> Box<dyn FnMut() -> [u8; 12]> {
        let mut n = 0u64;
        Box::new(move || {
            n += 1;
            let mut nonce = [0; 12];
            nonce[..8].copy_from_slice(&n.to_be_bytes());
            nonce
        })
    }

    /// A host and one guest (number 1) with their windows' contents, the
    /// relay between them done by hand.
    struct Pair {
        host: Sharing,
        guest: Sharing,
        host_windows: BTreeMap<u64, Vec<u8>>,
        guest_windows: Rc<RefCell<BTreeMap<u64, Vec<u8>>>>,
        /// The host's views keep what they show when a guest's edit comes,
        /// as a view does that leaves out what only the guest sees.
        host_ignores: bool,
        /// What the guest heard is lent, and was granted.
        offered: Vec<(String, Mode)>,
        granted: Vec<Grant>,
    }

    impl Pair {
        /// The key the pair seals with.
        fn key(&self) -> Key {
            Owner::new([6; 64]).key
        }

        fn new(windows: &[(u64, &str)]) -> Pair {
            let key = Owner::new([6; 64]).key;
            let mut pair = Pair {
                host: Sharing::host(key.clone(), counter()),
                guest: Sharing::guest(key, counter()),
                host_windows: windows
                    .iter()
                    .map(|(w, s)| (*w, s.as_bytes().to_vec()))
                    .collect(),
                guest_windows: Rc::default(),
                host_ignores: false,
                offered: Vec::new(),
                granted: Vec::new(),
            };
            pair.host_tick();
            pair.deliver();
            pair
        }

        fn current(windows: &BTreeMap<u64, Vec<u8>>) -> Vec<Current> {
            windows
                .iter()
                .map(|(&window, snapshot)| Current {
                    window,
                    spot: SPOT,
                    snapshot: snapshot.clone(),
                })
                .collect()
        }

        fn host_tick(&mut self) {
            self.host.tick(&Self::current(&self.host_windows));
        }

        fn guest_tick(&mut self) {
            let current = Self::current(&self.guest_windows.borrow());
            self.guest.tick(&current);
        }

        /// Carries everything waiting both ways until nothing is left,
        /// doing the effects as the windows would.
        fn deliver(&mut self) {
            while !self.host.outbox.is_empty() || !self.guest.outbox.is_empty() {
                for data in std::mem::take(&mut self.guest.outbox) {
                    let effects = self.host.received(&frame(1, &data), |_| None);
                    for effect in effects {
                        match effect {
                            Effect::Take { window, snapshot } => {
                                if !self.host_ignores {
                                    self.host_windows.insert(window, snapshot);
                                }
                                let shown = self.host_windows[&window].clone();
                                self.host.done(window, shown);
                            }
                            Effect::Lend { peer, id, dir } => {
                                let grant = Grant {
                                    problem: format!("lent to {peer}"),
                                    dir,
                                    ..Grant::default()
                                };
                                self.host.answer(peer, id, grant);
                            }
                            Effect::Opened { snapshot } => {
                                let next = self.host_windows.keys().max().map_or(1, |n| n + 1);
                                self.host_windows.insert(next, snapshot);
                            }
                            Effect::Shut { window } => {
                                self.host_windows.remove(&window);
                            }
                            _ => panic!("a host takes, opens, shuts and lends: {effect:?}"),
                        }
                    }
                }
                for data in std::mem::take(&mut self.host.outbox) {
                    let (_, sealed) = unframe(&data).expect("a frame");
                    let windows = Rc::clone(&self.guest_windows);
                    let effects = self
                        .guest
                        .received(sealed, |w| windows.borrow().get(&w).cloned());
                    for effect in effects {
                        match effect {
                            Effect::Show {
                                window, snapshot, ..
                            } => {
                                self.guest_windows
                                    .borrow_mut()
                                    .insert(window, snapshot.clone());
                                self.guest.done(window, snapshot);
                            }
                            Effect::Close { window } => {
                                self.guest_windows.borrow_mut().remove(&window);
                            }
                            Effect::Offered(mounts) => self.offered = mounts,
                            Effect::Granted(grant) => self.granted.push(grant),
                            Effect::Take { .. }
                            | Effect::Lend { .. }
                            | Effect::Opened { .. }
                            | Effect::Shut { .. } => {
                                panic!("a guest takes, opens, shuts and lends nothing")
                            }
                        }
                    }
                }
            }
        }

        fn guest_has(&self) -> Vec<(u64, String)> {
            self.guest_windows
                .borrow()
                .iter()
                .map(|(w, s)| (*w, String::from_utf8_lossy(s).into_owned()))
                .collect()
        }

        fn host_has(&self, window: u64) -> String {
            String::from_utf8_lossy(&self.host_windows[&window]).into_owned()
        }
    }

    #[test]
    fn guests_get_every_window_and_its_changes() {
        let mut pair = Pair::new(&[(1, "one"), (2, "two")]);
        assert_eq!(pair.guest_has(), [(1, "one".into()), (2, "two".into())]);

        pair.host_windows.insert(2, b"two, changed".to_vec());
        pair.host_windows.insert(3, b"three".to_vec());
        pair.host_windows.remove(&1);
        pair.host_tick();
        pair.deliver();
        assert_eq!(
            pair.guest_has(),
            [(2, "two, changed".into()), (3, "three".into())]
        );
    }

    #[test]
    fn guest_edits_reach_the_host_and_stay() {
        let mut pair = Pair::new(&[(1, "a")]);
        pair.guest_windows.borrow_mut().insert(1, b"ab".to_vec());
        pair.guest_tick();
        pair.deliver();
        assert_eq!(pair.host_has(1), "ab");

        pair.guest_windows.borrow_mut().insert(1, b"abc".to_vec());
        pair.host_tick();
        pair.deliver();
        assert_eq!(
            pair.guest_has(),
            [(1, "abc".into())],
            "the echo of ab does not undo c"
        );

        pair.guest_tick();
        pair.deliver();
        pair.host_tick();
        pair.deliver();
        assert_eq!(pair.host_has(1), "abc");
        assert_eq!(pair.guest_has(), [(1, "abc".into())]);
    }

    #[test]
    fn the_host_wins_once_the_guest_is_quiet() {
        let mut pair = Pair::new(&[(1, "a")]);
        pair.guest_windows.borrow_mut().insert(1, b"guest".to_vec());
        pair.guest_tick();
        pair.deliver();
        pair.host_tick();
        pair.deliver();
        pair.host_windows.insert(1, b"host".to_vec());
        pair.host_tick();
        pair.deliver();
        assert_eq!(pair.guest_has(), [(1, "host".into())]);
    }

    #[test]
    fn mounts_are_offered_when_they_change_and_to_who_comes_later() {
        let mut pair = Pair::new(&[(1, "a")]);
        let lent = vec![("shared".to_owned(), Mode::Read)];
        pair.host.offer(lent.clone());
        pair.deliver();
        assert_eq!(pair.offered, lent);

        pair.host.offer(lent.clone());
        assert!(pair.host.outbox.is_empty(), "no news, nothing sent");

        let key = pair.key();
        let mut later = Sharing::guest(key.clone(), counter());
        let hello = later.outbox.remove(0);
        pair.host.received(&frame(2, &hello), |_| None);
        let heard: Vec<Message> = std::mem::take(&mut pair.host.outbox)
            .iter()
            .filter_map(|data| unframe(data).filter(|(peer, _)| *peer == 2))
            .filter_map(|(_, sealed)| key.open(sealed))
            .filter_map(|m| Message::decode(&m))
            .collect();
        assert!(
            heard.contains(&Message::Offer { mounts: lent }),
            "{heard:?}"
        );

        pair.host.offer(Vec::new());
        pair.deliver();
        assert_eq!(pair.offered, [], "lending stopped");
    }

    #[test]
    fn questions_are_lent_to_the_guest_who_asked() {
        let mut pair = Pair::new(&[]);
        pair.guest.ask("/shared/noten".into());
        pair.deliver();
        let answers: Vec<(&str, &str)> = pair
            .granted
            .iter()
            .map(|g| (g.dir.as_str(), g.problem.as_str()))
            .collect();
        assert_eq!(answers, [("/shared/noten", "lent to 1")]);
    }

    #[test]
    fn edits_the_host_leaves_out_are_answered_all_the_same() {
        let mut pair = Pair::new(&[(1, "a")]);
        pair.host_ignores = true;
        pair.guest_windows
            .borrow_mut()
            .insert(1, b"a, zoomed".to_vec());
        pair.guest_tick();
        pair.deliver();
        pair.host_tick();
        pair.deliver();
        assert_eq!(pair.guest_has(), [(1, "a".into())], "the host's answer");

        pair.host_windows.insert(1, b"b".to_vec());
        pair.host_tick();
        pair.deliver();
        assert_eq!(pair.guest_has(), [(1, "b".into())], "and its changes after");
    }

    #[test]
    fn windows_closed_by_a_guest_close_for_everyone() {
        let mut pair = Pair::new(&[(1, "a"), (2, "b")]);
        pair.guest_windows.borrow_mut().remove(&1);
        pair.guest.dismissed(1);
        pair.host_windows.insert(1, b"a, changed".to_vec());
        pair.host_tick();
        pair.deliver();
        assert_eq!(
            pair.guest_has(),
            [(2, "b".into())],
            "the change on the way stays out"
        );
        assert_eq!(
            pair.host_windows.keys().collect::<Vec<_>>(),
            [&2],
            "the host closed it"
        );
        pair.host_tick();
        pair.deliver();
        assert_eq!(pair.guest_has(), [(2, "b".into())]);
    }

    #[test]
    fn windows_opened_by_a_guest_are_the_hosts() {
        let mut pair = Pair::new(&[(1, "a")]);
        pair.guest.open(b"c".to_vec());
        pair.deliver();
        assert_eq!(
            pair.host_windows.get(&2).map(Vec::as_slice),
            Some(&b"c"[..])
        );
        pair.host_tick();
        pair.deliver();
        assert_eq!(pair.guest_has(), [(1, "a".into()), (2, "c".into())]);
    }

    #[test]
    fn the_log_says_what_goes_by() {
        let mut pair = Pair::new(&[(1, "a")]);
        pair.guest.dismissed(1);
        pair.host.offer(vec![("shared".into(), Mode::Read)]);
        let guest_sent = pair.guest.describe(&pair.guest.outbox[0]);
        let host_sent = pair.host.describe(&pair.host.outbox[0]);
        assert_eq!(guest_sent, "Shut 1");
        assert_eq!(host_sent, "all: Offer [shared ro]");
        assert_eq!(pair.host.describe(b"ab"), "2 bytes, no frame");
        assert_eq!(pair.guest.describe(b"garbage"), "7 bytes, not for this key");
    }

    #[test]
    fn guests_shut_only_windows_the_host_has() {
        let mut pair = Pair::new(&[(1, "a")]);
        pair.guest.dismissed(9);
        pair.deliver();
        assert_eq!(pair.host_windows.keys().collect::<Vec<_>>(), [&1]);
    }

    #[test]
    fn the_status_line_tells_the_best_standing() {
        let cases: [(&[Standing], &str); 8] = [
            (&[], ""),
            (&[Standing::Alone, Standing::Alone], ""),
            (
                &[Standing::GuestWaiting, Standing::Guest],
                "In a shared session",
            ),
            (
                &[Standing::HostWaiting, Standing::Hosting { guests: 0 }],
                "Shared, no guests yet",
            ),
            (
                &[
                    Standing::Hosting { guests: 1 },
                    Standing::Hosting { guests: 3 },
                ],
                "Shared with 3 guests",
            ),
            (
                &[Standing::HostWaiting, Standing::GuestWaiting],
                "Shared, waiting for the relay",
            ),
            (&[Standing::HostElsewhere], "Shared from another tab"),
            (
                &[Standing::HostElsewhere, Standing::Hosting { guests: 2 }],
                "Shared with 2 guests",
            ),
        ];
        for (standings, want) in cases {
            let tokens: Vec<String> = standings.iter().map(|s| s.token()).collect();
            assert_eq!(
                summary(tokens.iter().map(String::as_str)),
                want,
                "{standings:?}"
            );
        }
    }

    #[test]
    fn strangers_and_garbage_change_nothing() {
        let mut pair = Pair::new(&[(1, "a")]);
        let stranger = Owner::new([9; 64]).key;
        let forged = stranger.seal(
            [1; 12],
            &Message::Edit {
                window: 1,
                edit: 1,
                snapshot: b"forged".to_vec(),
            }
            .encode(),
        );
        let cases: [&[u8]; 3] = [&frame(1, &forged), &frame(1, b"garbage"), b"ab"];
        for data in cases {
            assert_eq!(pair.host.received(data, |_| None), [], "{data:?}");
        }
        assert_eq!(pair.host_has(1), "a");
    }
}
