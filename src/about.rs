// SPDX-License-Identifier: GPL-3.0-only
//! What an application tells about itself, in its Info box and in crash
//! reports: its name, the version that runs, who made it, the license,
//! where it lives, and the wimp it is built with. [`about!`](crate::about!) fills it in
//! from the application's Cargo.toml and from what the build adds:
//! wimp's `scripts/web.sh` and `release.sh` and the `wimp.lib.buildEnv`
//! of the Nix flake set
//!
//! - `WIMP_APP_VERSION`: the version from git, `1.2.3` on a release tag,
//!   `1.2.3-4-gabc1234` four commits later, `-dirty` with changes;
//! - `WIMP_COMMIT`: the commit of wimp, from Cargo.lock.
//!
//! A plain `cargo build` has neither: then the version is the one in
//! Cargo.toml.
//!
//! ```
//! let about = wimp::about!("hello");
//! assert_eq!(about.name, "hello");
//! assert!(about.text().starts_with("hello "));
//! ```

use crate::app::Action;
use crate::canvas::{Canvas, Rect};
use crate::dialog::{Dialog, DialogEvent};
use crate::font::Font;
use crate::input::Input;

/// An application's particulars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct About {
    /// The program's name, as the user knows it.
    pub name: &'static str,
    /// What runs: the build's version, else Cargo.toml's.
    pub version: &'static str,
    /// Cargo.toml's `authors`, colon-separated as Cargo gives them.
    pub authors: &'static str,
    /// Cargo.toml's `license`.
    pub license: &'static str,
    /// Cargo.toml's `homepage`.
    pub homepage: &'static str,
}

/// The application's [`About`], from its Cargo.toml and build: in the
/// program's own crate, so that the values are its own.
#[macro_export]
macro_rules! about {
    ($name:expr) => {
        $crate::about::About {
            name: $name,
            version: match option_env!("WIMP_APP_VERSION") {
                Some(version) => version,
                None => env!("CARGO_PKG_VERSION"),
            },
            authors: env!("CARGO_PKG_AUTHORS"),
            license: env!("CARGO_PKG_LICENSE"),
            homepage: env!("CARGO_PKG_HOMEPAGE"),
        }
    };
}

/// wimp's version and, where the build says, its commit: `0.2.3
/// (1a2b3c4)`.
pub fn wimp_version() -> String {
    version_with_commit(env!("CARGO_PKG_VERSION"), option_env!("WIMP_COMMIT"))
}

fn version_with_commit(version: &str, commit: Option<&str>) -> String {
    match commit.filter(|c| !c.is_empty()) {
        Some(commit) => format!("{version} ({commit})"),
        None => version.to_owned(),
    }
}

impl About {
    /// What the Info box says, a line each; what Cargo.toml leaves out
    /// is left out.
    pub fn text(&self) -> String {
        self.text_with(&wimp_version())
    }

    fn text_with(&self, wimp: &str) -> String {
        let authors = self.authors.replace(':', ", ");
        let lines = [
            format!("{} {}", self.name, self.version),
            if authors.is_empty() {
                String::new()
            } else {
                format!("(c) {authors}")
            },
            if self.license.is_empty() {
                String::new()
            } else {
                format!("License: {}, no warranty", self.license)
            },
            self.homepage.to_owned(),
            format!("wimp {wimp}"),
        ];
        lines
            .into_iter()
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The Info box: [`About::text`] and an OK button, which answers
    /// `ok`, as do Return and Escape.
    pub fn dialog<T: Copy>(&self, ok: T) -> Dialog<T> {
        Dialog::new(&format!("About {}", self.name), &self.text())
            .button("OK", ok)
            .default()
            .cancel()
    }
}

/// The Info box a window shows over itself, while it is open: for an
/// `INFO` command.
#[derive(Default)]
pub struct InfoBox(Option<Dialog<()>>);

impl InfoBox {
    /// Opens the box on `about`.
    pub fn open(&mut self, about: &About) {
        self.0 = Some(about.dialog(()));
    }

    /// Whether the box shows.
    pub fn is_open(&self) -> bool {
        self.0.is_some()
    }

    /// Takes `input` while the box is open, in a window of `bounds`:
    /// what the window does then. `None` when the input is the window's:
    /// the box is closed, or it is a resize or a change of focus.
    pub fn handle<V>(&mut self, input: Input, bounds: Rect, font: &Font) -> Option<Action<V>> {
        if matches!(input, Input::Resize { .. } | Input::Focus(_)) {
            return None;
        }
        let dialog = self.0.as_mut()?;
        Some(match dialog.handle(input, bounds, font) {
            DialogEvent::None => Action::None,
            DialogEvent::Redraw => Action::Redraw,
            DialogEvent::Chosen(()) => {
                self.0 = None;
                Action::Redraw
            }
        })
    }

    /// Draws the box over a window of `bounds`, if it is open.
    pub fn draw(&self, canvas: &mut Canvas, bounds: Rect, font: &Font) {
        if let Some(dialog) = &self.0 {
            dialog.draw(canvas, bounds, font);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::{Key, Stroke};

    const FULL: About = About {
        name: "rsfiler",
        version: "0.1.0-3-gabc1234",
        authors: "Sascha Teske:Ingo Muhlack",
        license: "GPL-3.0-or-later",
        homepage: "https://git.int.m11s.de/slaxor/rsfiler",
    };

    #[test]
    fn the_text_has_what_cargo_toml_and_the_build_tell() {
        let bare = About {
            authors: "",
            license: "",
            homepage: "",
            ..FULL
        };
        let cases = [
            (
                FULL,
                "rsfiler 0.1.0-3-gabc1234\n(c) Sascha Teske, Ingo Muhlack\nLicense: GPL-3.0-or-later, no warranty\n\
                 https://git.int.m11s.de/slaxor/rsfiler\nwimp 0.2.4 (1a2b3c4)",
            ),
            (bare, "rsfiler 0.1.0-3-gabc1234\nwimp 0.2.4 (1a2b3c4)"),
        ];
        for (about, want) in cases {
            assert_eq!(about.text_with("0.2.4 (1a2b3c4)"), want);
        }
    }

    #[test]
    fn the_info_box_takes_input_until_it_closes() {
        let (bounds, font) = (Rect::new(0, 0, 640, 480), Font::spleen());
        let mut info = InfoBox::default();
        let escape = Input::Key(Stroke::plain(Key::Escape));
        assert_eq!(
            info.handle::<()>(escape, bounds, &font),
            None,
            "closed: the window's"
        );
        info.open(&FULL);
        let cases = [
            (Input::Resize { w: 9, h: 9 }, None, true),
            (Input::Char('x'), Some(Action::None), true),
            (
                Input::Key(Stroke::plain(Key::Return)),
                Some(Action::Redraw),
                false,
            ),
        ];
        for (input, want, open) in cases {
            assert_eq!(info.handle::<()>(input, bounds, &font), want, "{input:?}");
            assert_eq!(info.is_open(), open, "{input:?}");
        }
    }

    #[test]
    fn wimps_commit_shows_when_the_build_gives_it() {
        let cases = [
            (Some("1a2b3c4"), "0.2.4 (1a2b3c4)"),
            (Some(""), "0.2.4"),
            (None, "0.2.4"),
        ];
        for (commit, want) in cases {
            assert_eq!(version_with_commit("0.2.4", commit), want, "{commit:?}");
        }
    }
}
