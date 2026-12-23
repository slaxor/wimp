// SPDX-License-Identifier: GPL-3.0-only
//! Programs on the user's computer, run in the background: LilyPond for
//! a score, nmap for a network map. Natively they are started directly.
//! A page in the browser cannot do that; it asks `wimp-agent` (in
//! `agent/`), which the user installs on the same computer. The agent runs
//! only programs it has rules for, and asks the user before a page runs
//! one for the first time. Page and agent talk over the loopback
//! interface: neither code nor data leaves the computer.
//!
//! ```
//! # #[cfg(unix)] {
//! use wimp::program::{Event, Program};
//!
//! let running = Program::new("tr")
//!     .command(["sh", "-c", "tr a-z A-Z < score.txt > loud.txt"])
//!     .input("score.txt", "ceg")
//!     .output("loud.txt")
//!     .start()?;
//! let mut loud = None;
//! // A view does this once, in `View::woken`.
//! while loud.is_none() {
//!     for event in running.events() {
//!         match event {
//!             Event::Output(file) => loud = Some(file.bytes),
//!             Event::Ended(Err(problem)) => panic!("{problem}"),
//!             _ => {}
//!         }
//!     }
//! }
//! assert_eq!(loud.as_deref(), Some(b"CEG".as_slice()));
//! # }
//! # Ok::<(), std::io::Error>(())
//! ```

#[cfg_attr(not(target_arch = "wasm32"), path = "native.rs")]
#[cfg_attr(target_arch = "wasm32", path = "web.rs")]
mod backend;
mod protocol;

use std::io;

pub use protocol::{AgentKey, Hello, NONCE_LEN, Request, welcome};

#[cfg(target_arch = "wasm32")]
pub use backend::{forget_agent, is_guest};

/// Where `wimp-agent` listens: on this computer only. The page's Content
/// Security Policy (`image/nginx.conf.template`) names it too.
pub const AGENT: &str = "127.0.0.1:7171";
/// The largest file a program gets or gives back.
pub const LARGEST_FILE: usize = 64 << 20;

/// A program to run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    name: String,
    command: Vec<String>,
    args: Vec<String>,
    inputs: Vec<File>,
    outputs: Vec<String>,
}

/// A file a program works on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// Without a directory; see [`is_file_name`].
    pub name: String,
    /// What is in it.
    pub bytes: Vec<u8>,
}

/// What a running program does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// It wrote this to its standard output,
    Out(Vec<u8>),
    /// or this to its standard error.
    Err(Vec<u8>),
    /// It left this file behind, one it was asked for.
    Output(File),
    /// It is done, or this kept it from getting there. The last event.
    Ended(Result<(), String>),
}

/// A program under way; dropping it stops the program.
pub struct Running(backend::Running);

impl Program {
    /// The program `name`: natively what the shell would run, in the
    /// browser the one of that name in the agent's rules.
    pub fn new(name: &str) -> Program {
        Program {
            name: name.into(),
            command: vec![name.into()],
            ..Program::default()
        }
    }

    /// The words that run it natively instead of its name, from the
    /// application's settings say. The agent has its own idea.
    pub fn command<W: Into<String>>(mut self, words: impl IntoIterator<Item = W>) -> Program {
        self.command = words.into_iter().map(Into::into).collect();
        self
    }

    /// Adds arguments.
    pub fn args<W: Into<String>>(mut self, args: impl IntoIterator<Item = W>) -> Program {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Puts a file where the program runs: with inputs or outputs that
    /// is a directory of its own, gone when it ends.
    pub fn input(mut self, name: &str, bytes: impl Into<Vec<u8>>) -> Program {
        self.inputs.push(File {
            name: name.into(),
            bytes: bytes.into(),
        });
        self
    }

    /// Asks for the file `name` the program writes; see
    /// [`Event::Output`].
    pub fn output(mut self, name: &str) -> Program {
        self.outputs.push(name.into());
        self
    }

    /// Starts it. Whenever [`Running::events`] has something, the views
    /// are woken (see [`crate::app::View::woken`]).
    pub fn start(self) -> io::Result<Running> {
        self.start_with(wake_views)
    }

    /// Starts it, and calls `wake` instead whenever there is something:
    /// natively from another thread.
    pub fn start_with(self, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Running> {
        let names = self.inputs.iter().map(|f| &f.name).chain(&self.outputs);
        if let Some(bad) = names.into_iter().find(|name| !is_file_name(name)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{}: {bad:?} is no name for a file", self.name),
            ));
        }
        backend::start(self, wake).map(Running)
    }
}

impl Running {
    /// What happened since the last call. A program that writes a lot
    /// waits until this is called.
    pub fn events(&self) -> Vec<Event> {
        self.0.events()
    }
}

/// With the `winit` feature there are views to wake.
fn wake_views() {
    #[cfg(feature = "winit")]
    crate::frontend::wake();
}

/// A plain name: it stays in the program's directory, and does not pass
/// for an option.
pub fn is_file_name(name: &str) -> bool {
    (1..=255).contains(&name.len())
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-()".contains(c))
}

#[cfg(all(test, unix))]
mod tests;
