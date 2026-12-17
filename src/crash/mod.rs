// SPDX-License-Identifier: GPL-3.0-only
//! Crash reports. When the program panics, a window shows what happened
//! (the message, where, a backtrace, the last inputs, the system) and
//! asks whether to send it to the developer, with a line for what the
//! user was doing. Nothing is sent unless they choose Send.
//!
//! Call [`init`] first thing in `main`, before anything that could
//! panic. Where reports go comes from the build's environment
//! ([`crash_destination!`](crate::crash_destination)), so it stays out
//! of the source; a build without it keeps reports on disk and offers
//! none:
//!
//! ```no_run
//! use wimp::crash::{self, Destination};
//!
//! const CRASH_REPORTS: Option<Destination> = wimp::crash_destination!();
//!
//! fn main() {
//!     crash::init("hello", env!("CARGO_PKG_VERSION"), CRASH_REPORTS);
//!     // ... frontend::run(...)
//! }
//! ```
//!
//! A panic saves the report in the `crashes` directory next to the
//! program's configuration ([`crate::frontend::config_dir`]). Natively
//! the program then starts itself again as a small window for the
//! report, since the panicking process cannot go on (on macOS it aborts
//! inside the system's drawing). In the browser the page offers the
//! report when it is loaded again. A report that was neither sent nor
//! discarded is offered at the next start.
//!
//! Reports go to an S3 bucket as `<app>/<version>/<time>-<id>.txt`. The
//! key travels inside the program, so anyone with the program has it:
//! give it write access only, no read, and give the bucket a quota.

#[cfg_attr(not(target_arch = "wasm32"), path = "native.rs")]
#[cfg_attr(target_arch = "wasm32", path = "web.rs")]
mod platform;
mod report;
#[cfg(not(target_arch = "wasm32"))]
mod view;

use std::collections::VecDeque;
use std::io;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::frontend;
use crate::input::Input;
use crate::store;
use crate::time::{Instant, SystemTime};
use report::Report;

/// How many inputs a report shows.
const TRAIL_LENGTH: usize = 40;

/// Where reports go: an S3 bucket and a key that may write to it.
#[derive(Clone, Copy, Debug)]
pub struct Destination {
    /// The server, e.g. `https://objs.example.org`.
    pub endpoint: &'static str,
    /// The bucket for reports.
    pub bucket: &'static str,
    /// The S3 region; Garage's default is `garage`.
    pub region: &'static str,
    /// The key ID. It is public: allow it to write, not to read.
    pub access_key: &'static str,
    /// The secret of that key.
    pub secret_key: &'static str,
}

impl Destination {
    /// The destination from the build's settings, if all are there and
    /// not empty; the region is Garage's, `garage`. Meant for
    /// [`crash_destination!`](crate::crash_destination): a CI variable
    /// that is not set reaches the build as an empty string.
    ///
    /// ```
    /// use wimp::crash::Destination;
    ///
    /// let at = |bucket, secret| {
    ///     Destination::from_build(Some("https://objs.example.org"), bucket, Some("GK1"), secret)
    /// };
    /// assert!(at(Some("crashes"), Some("s3cret")).is_some());
    /// assert!(at(Some("crashes"), Some("")).is_none());
    /// assert!(at(None, Some("s3cret")).is_none());
    /// ```
    pub const fn from_build(
        endpoint: Option<&'static str>,
        bucket: Option<&'static str>,
        access_key: Option<&'static str>,
        secret_key: Option<&'static str>,
    ) -> Option<Destination> {
        match (endpoint, bucket, access_key, secret_key) {
            (Some(endpoint), Some(bucket), Some(access_key), Some(secret_key))
                if !endpoint.is_empty()
                    && !bucket.is_empty()
                    && !access_key.is_empty()
                    && !secret_key.is_empty() =>
            {
                Some(Destination {
                    endpoint,
                    bucket,
                    region: "garage",
                    access_key,
                    secret_key,
                })
            }
            _ => None,
        }
    }
}

/// The [`Destination`] the program was built with: from the environment
/// variables `CRASH_REPORTS_ENDPOINT`, `CRASH_REPORTS_BUCKET`,
/// `CRASH_REPORTS_KEY_ID` and `CRASH_REPORTS_SECRET` at compile time,
/// `None` unless all are set.
///
/// ```
/// use wimp::crash::Destination;
///
/// const CRASH_REPORTS: Option<Destination> = wimp::crash_destination!();
/// ```
#[macro_export]
macro_rules! crash_destination {
    () => {
        $crate::crash::Destination::from_build(
            option_env!("CRASH_REPORTS_ENDPOINT"),
            option_env!("CRASH_REPORTS_BUCKET"),
            option_env!("CRASH_REPORTS_KEY_ID"),
            option_env!("CRASH_REPORTS_SECRET"),
        )
    };
}

/// The program, as [`init`] was told.
struct Setup {
    app: &'static str,
    version: &'static str,
    to: Option<Destination>,
    started: Instant,
}

static SETUP: OnceLock<Setup> = OnceLock::new();
static TRAIL: Mutex<VecDeque<(f64, u64, Input)>> = Mutex::new(VecDeque::new());
/// Set by the first panic. Later ones follow from it (in the browser the
/// page goes on with half-done state) and get no report of their own.
static CRASHED: AtomicBool = AtomicBool::new(false);

/// Sets up crash reports for `app` at `version`, sent to `to`. Without a
/// destination a crash only saves the report and says where.
///
/// Natively, in the process started to show reports, this shows them
/// and ends the process when their windows close; it does not return.
pub fn init(app: &'static str, version: &'static str, to: Option<Destination>) {
    let setup = SETUP.get_or_init(|| Setup {
        app,
        version,
        to,
        started: Instant::now(),
    });
    platform::init(setup);
    std::panic::set_hook(Box::new(hook));
}

/// Whether [`init`] ran.
#[cfg(target_arch = "wasm32")]
pub(crate) fn installed() -> bool {
    SETUP.get().is_some()
}

/// Remembers `input` to window `window` for a report; pointer motion is
/// left out.
pub(crate) fn note(window: u64, input: Input) {
    let (Some(setup), false) = (SETUP.get(), matches!(input, Input::Motion { .. })) else {
        return;
    };
    let Ok(mut trail) = TRAIL.lock() else {
        return;
    };
    if trail.len() == TRAIL_LENGTH {
        trail.pop_front();
    }
    trail.push_back((setup.started.elapsed().as_secs_f64(), window, input));
}

/// The reports waiting to be sent or discarded, oldest first; none
/// without a destination.
pub(crate) fn pending() -> Vec<PathBuf> {
    let setup = SETUP.get().filter(|s| s.to.is_some());
    let Some(dir) = setup.and_then(|s| reports_dir(s.app)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = store::list(&dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| !e.dir && e.name.ends_with(".txt"))
        .map(|e| dir.join(e.name))
        .collect();
    files.sort();
    files
}

/// Sends the report in `file` with the user's `comment`, then deletes
/// the file.
pub(crate) fn send(file: &Path, comment: &str) -> io::Result<()> {
    let setup = SETUP
        .get()
        .ok_or_else(|| io::Error::other("crash reports not set up"))?;
    let name = file
        .file_name()
        .ok_or_else(|| io::Error::other("a report without a name"))?;
    let key = format!("{}/{}/{}", setup.app, setup.version, name.to_string_lossy());
    let text = report::with_comment(&store::read_to_string(file)?, comment);
    let to = setup
        .to
        .ok_or_else(|| io::Error::other("this build has no key to send reports with"))?;
    platform::upload(&to, &key, text.as_bytes())?;
    store::remove_file(file)
}

/// Deletes the report in `file` unsent.
pub(crate) fn discard(file: &Path) -> io::Result<()> {
    store::remove_file(file)
}

/// The program's name, for windows about its crash.
pub(crate) fn app() -> &'static str {
    SETUP.get().map_or("program", |s| s.app)
}

/// The panic hook: tells the user, saves the report and shows it.
fn hook(info: &PanicHookInfo) {
    frontend::report(&info.to_string());
    let (Some(setup), false) = (SETUP.get(), CRASHED.swap(true, Ordering::SeqCst)) else {
        return;
    };
    let Some(dir) = reports_dir(setup.app) else {
        return;
    };
    let now = SystemTime::now();
    let file = dir.join(report::file_name(now, setup.started.elapsed().as_nanos()));
    let text = Report::new(setup, info, now).text();
    match store::create_dir_all(&dir).and_then(|()| store::write(&file, text)) {
        Ok(()) if setup.to.is_some() => platform::crashed(),
        Ok(()) => frontend::report(&format!("crash report: {}", file.display())),
        Err(e) => frontend::report(&format!("{}: {e}", file.display())),
    }
}

fn reports_dir(app: &str) -> Option<PathBuf> {
    frontend::config_dir(app).map(|d| d.join("crashes"))
}

/// The inputs remembered so far, if no one else holds them (the panic
/// may have struck while they were being noted).
fn trail() -> Vec<(f64, u64, Input)> {
    TRAIL
        .try_lock()
        .map(|t| t.iter().copied().collect())
        .unwrap_or_default()
}
