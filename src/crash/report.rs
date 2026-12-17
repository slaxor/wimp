// SPDX-License-Identifier: GPL-3.0-only
//! The text of a crash report, and the times in it.

use std::hash::{BuildHasher, RandomState};
use std::panic::PanicHookInfo;

use super::{Setup, platform, trail};
use crate::input::{Button, Input};
use crate::time::{SystemTime, UNIX_EPOCH};

/// What a report says.
pub(super) struct Report {
    app: String,
    version: String,
    when: Utc,
    uptime: f64,
    message: String,
    location: String,
    thread: String,
    system: String,
    trail: Vec<String>,
    backtrace: String,
}

impl Report {
    /// The report on the panic `info`, at `now`.
    pub(super) fn new(setup: &Setup, info: &PanicHookInfo, now: SystemTime) -> Report {
        Report {
            app: setup.app.into(),
            version: setup.version.into(),
            when: Utc::at(now),
            uptime: setup.started.elapsed().as_secs_f64(),
            message: info.payload_as_str().unwrap_or("(no message)").into(),
            location: info
                .location()
                .map_or_else(|| "(unknown)".into(), ToString::to_string),
            thread: std::thread::current().name().unwrap_or("(unnamed)").into(),
            system: platform::system(),
            trail: trail()
                .iter()
                .map(|(at, window, input)| {
                    format!("{at:9.3}s  window {window}  {}", describe(input))
                })
                .collect(),
            backtrace: std::backtrace::Backtrace::force_capture().to_string(),
        }
    }

    /// The report as sent: plain text, the facts first.
    pub(super) fn text(&self) -> String {
        let trail = match self.trail.as_slice() {
            [] => "  (none)".to_owned(),
            lines => lines.join("\n"),
        };
        format!(
            "{} {} crashed\n\
             \n\
             message:  {}\n\
             where:    {}\n\
             thread:   {}\n\
             when:     {} (running {:.1}s)\n\
             system:   {} {}, {}\n\
             wimp:     {}\n\
             \n\
             last inputs, seconds since start:\n{trail}\n\
             \n\
             backtrace:\n{}\n",
            self.app,
            self.version,
            self.message,
            self.location,
            self.thread,
            self.when.readable(),
            self.uptime,
            std::env::consts::OS,
            std::env::consts::ARCH,
            self.system,
            crate::about::wimp_version(),
            self.backtrace.trim_end(),
        )
    }
}

/// The report `text` with what the user wrote about it.
pub(super) fn with_comment(text: &str, comment: &str) -> String {
    match comment.trim() {
        "" => text.to_owned(),
        comment => format!("comment:  {comment}\n\n{text}"),
    }
}

/// A name for a report made at `now`: sorts by time and does not clash
/// with others. `salt` adds what differs between processes, such as how
/// long they ran (the browser has no process IDs).
pub(super) fn file_name(now: SystemTime, salt: u128) -> String {
    let nanos = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let id = RandomState::new().hash_one((nanos, salt));
    format!("{}-{:08x}.txt", Utc::at(now).compact(), id as u32)
}

/// An input as a report shows it. Typed characters stay out: the report
/// should not carry what the user wrote.
fn describe(input: &Input) -> String {
    match *input {
        Input::Char(_) => "typed a character".into(),
        Input::Key(stroke) => format!("key {}", stroke.label()),
        Input::Press { x, y, button } => format!("{} at {x},{y}", button_name(button)),
        Input::Repeat { x, y, count } => format!("click {count} at {x},{y}"),
        Input::Release { button } => format!("{} released", button_name(button)),
        Input::Motion { x, y } => format!("pointer at {x},{y}"),
        Input::Wheel(lines) => format!("wheel {lines}"),
        Input::Resize { w, h } => format!("size {w}x{h}"),
        Input::Focus(true) => "focus".into(),
        Input::Focus(false) => "focus lost".into(),
        Input::CloseRequest => "close".into(),
    }
}

fn button_name(button: Button) -> &'static str {
    match button {
        Button::Select => "Select",
        Button::Menu => "Menu",
        Button::Adjust => "Adjust",
    }
}

/// A moment as a UTC calendar date and time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Utc {
    year: i64,
    month: u32,
    day: u32,
    seconds: u32,
}

impl Utc {
    /// `time` in UTC; times before 1970 count as 1970.
    pub(super) fn at(time: SystemTime) -> Utc {
        let secs = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let (days, seconds) = (secs / 86_400, (secs % 86_400) as u32);
        let (year, month, day) = civil(days as i64);
        Utc {
            year,
            month,
            day,
            seconds,
        }
    }

    /// `2026-12-14 10:14:21 UTC`
    pub(super) fn readable(&self) -> String {
        let (h, m, s) = self.clock();
        format!(
            "{}-{:02}-{:02} {h:02}:{m:02}:{s:02} UTC",
            self.year, self.month, self.day
        )
    }

    /// `20261214T101421Z`, as S3 signatures want it.
    pub(super) fn compact(&self) -> String {
        let (h, m, s) = self.clock();
        format!(
            "{}{:02}{:02}T{h:02}{m:02}{s:02}Z",
            self.year, self.month, self.day
        )
    }

    fn clock(&self) -> (u32, u32, u32) {
        (
            self.seconds / 3600,
            self.seconds / 60 % 60,
            self.seconds % 60,
        )
    }
}

/// Year, month and day of the `days`th day after 1970-01-01 (Howard
/// Hinnant's `civil_from_days`).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::keymap::{Key, Stroke};

    #[test]
    fn times_read_as_utc() {
        let cases = [
            (0, "1970-01-01 00:00:00 UTC", "19700101T000000Z"),
            (951_782_400, "2000-02-29 00:00:00 UTC", "20000229T000000Z"),
            (1_797_246_861, "2026-12-14 11:14:21 UTC", "20261214T111421Z"),
            (4_107_542_399, "2100-02-28 23:59:59 UTC", "21000228T235959Z"),
        ];
        for (secs, readable, compact) in cases {
            let utc = Utc::at(UNIX_EPOCH + Duration::from_secs(secs));
            assert_eq!(
                (utc.readable().as_str(), utc.compact().as_str()),
                (readable, compact)
            );
        }
    }

    #[test]
    fn inputs_are_described_without_what_was_typed() {
        let cases = [
            (Input::Char('p'), "typed a character"),
            (Input::Key(Stroke::plain(Key::F(3))), "key F3"),
            (
                Input::Press {
                    x: 3,
                    y: 4,
                    button: Button::Menu,
                },
                "Menu at 3,4",
            ),
            (Input::Resize { w: 800, h: 600 }, "size 800x600"),
            (Input::CloseRequest, "close"),
        ];
        for (input, want) in cases {
            assert_eq!(describe(&input), want);
        }
    }

    #[test]
    fn comments_come_first_when_there_is_one() {
        let cases = [
            ("", "report\n"),
            ("  ", "report\n"),
            (" saved twice ", "comment:  saved twice\n\nreport\n"),
        ];
        for (comment, want) in cases {
            assert_eq!(with_comment("report\n", comment), want);
        }
    }

    #[test]
    fn file_names_sort_by_time() {
        let early = file_name(UNIX_EPOCH + Duration::from_secs(1_797_246_861), 1);
        let late = file_name(UNIX_EPOCH + Duration::from_secs(1_797_246_862), 1);
        assert!(early.starts_with("20261214T111421Z-"), "{early}");
        assert!(early.ends_with(".txt") && early < late, "{early} {late}");
    }
}
