// SPDX-License-Identifier: GPL-3.0-only
//! `wimp-agent --install`, for a downloaded binary: where it puts itself
//! and what makes it start when the user logs in. Linux: the binary in
//! `~/.local/bin`, an XDG autostart entry and a menu entry for `--show`.
//! macOS: the binary below `~/Library/Application Support`, a launch
//! agent. Windows: the binary in `%LOCALAPPDATA%`, a value under the
//! user's `Run` key. Nothing needs administrator rights, and what the
//! user allowed and the key stay where they are.

use std::path::{Path, PathBuf};

/// The systems `--install` knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}

impl Os {
    /// The system this was built for, if `--install` knows it.
    pub fn this() -> Option<Os> {
        match std::env::consts::OS {
            "linux" => Some(Os::Linux),
            "macos" => Some(Os::MacOs),
            "windows" => Some(Os::Windows),
            _ => None,
        }
    }
}

/// A file `--install` writes, and what goes in.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub text: String,
}

/// Where everything goes for a user whose home is `home` (on Windows:
/// whose `%LOCALAPPDATA%` is `home`).
#[derive(Debug, PartialEq, Eq)]
pub struct Install {
    pub binary: PathBuf,
    /// Written by `--install`, removed by `--uninstall`.
    pub entries: Vec<Entry>,
    /// Windows starts it through the registry: the `Run` value's name.
    pub run_value: Option<&'static str>,
}

/// The name everything goes by.
pub const NAME: &str = "wimp-agent";
/// The launch agent's label on macOS.
const LABEL: &str = "de.microprojects.wimp-agent";
/// The user's `Run` key on Windows.
pub const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Where `--install` puts things on `os`.
pub fn plan(os: Os, home: &Path) -> Install {
    match os {
        Os::Linux => {
            let binary = home.join(".local/bin").join(NAME);
            let entries = vec![
                Entry {
                    path: home
                        .join(".config/autostart")
                        .join(format!("{NAME}.desktop")),
                    text: desktop_entry(&binary, None),
                },
                Entry {
                    path: home
                        .join(".local/share/applications")
                        .join(format!("{NAME}.desktop")),
                    text: desktop_entry(&binary, Some("--show")),
                },
            ];
            Install {
                binary,
                entries,
                run_value: None,
            }
        }
        Os::MacOs => {
            let binary = home
                .join("Library/Application Support")
                .join(NAME)
                .join(NAME);
            let entries = vec![Entry {
                path: home
                    .join("Library/LaunchAgents")
                    .join(format!("{LABEL}.plist")),
                text: launch_agent(&binary),
            }];
            Install {
                binary,
                entries,
                run_value: None,
            }
        }
        Os::Windows => Install {
            binary: home.join(NAME).join(format!("{NAME}.exe")),
            entries: Vec::new(),
            run_value: Some(NAME),
        },
    }
}

/// A `.desktop` file that runs `binary`, with `argument` for the menu.
fn desktop_entry(binary: &Path, argument: Option<&str>) -> String {
    let exec = match argument {
        Some(argument) => format!("{} {argument}", quoted(binary)),
        None => quoted(binary),
    };
    let menu = if argument.is_some() {
        "Comment=What it runs for pages in the browser, and what you allowed\nCategories=Utility;\n"
    } else {
        "X-GNOME-Autostart-enabled=true\nNoDisplay=true\n"
    };
    format!(
        "[Desktop Entry]\nType=Application\nName=wimp-agent\nExec={exec}\nTerminal=false\n{menu}"
    )
}

/// A launch agent that starts `binary` when the user logs in.
fn launch_agent(binary: &Path) -> String {
    let binary = xml_escaped(&binary.display().to_string());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{binary}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#
    )
}

/// `path` as an `Exec=` line takes it: in quotes when it has a space,
/// with the characters the specification reserves escaped.
fn quoted(path: &Path) -> String {
    let text = path.display().to_string();
    if !text.contains([' ', '"', '\\', '`', '$']) {
        return text;
    }
    let escaped: String = text
        .chars()
        .flat_map(|c| match c {
            '"' | '`' | '$' | '\\' => vec!['\\', c],
            c => vec![c],
        })
        .collect();
    format!("\"{escaped}\"")
}

fn xml_escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Whether `dir` is in `path`, a `PATH` as the environment has it.
pub fn on_path(dir: &Path, path: &std::ffi::OsStr) -> bool {
    std::env::split_paths(path).any(|d| d == dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_gets_its_places() {
        let home = Path::new("/home/ann");
        let cases = [
            (
                Os::Linux,
                "/home/ann/.local/bin/wimp-agent",
                vec![
                    "/home/ann/.config/autostart/wimp-agent.desktop",
                    "/home/ann/.local/share/applications/wimp-agent.desktop",
                ],
                None,
            ),
            (
                Os::MacOs,
                "/home/ann/Library/Application Support/wimp-agent/wimp-agent",
                vec!["/home/ann/Library/LaunchAgents/de.microprojects.wimp-agent.plist"],
                None,
            ),
            (
                Os::Windows,
                "/home/ann/wimp-agent/wimp-agent.exe",
                vec![],
                Some("wimp-agent"),
            ),
        ];
        for (os, binary, entries, run_value) in cases {
            let plan = plan(os, home);
            let paths: Vec<&Path> = plan.entries.iter().map(|e| e.path.as_path()).collect();
            let want: Vec<&Path> = entries.iter().map(Path::new).collect();
            assert_eq!(
                (plan.binary.as_path(), paths, plan.run_value),
                (Path::new(binary), want, run_value),
                "{os:?}"
            );
        }
    }

    #[test]
    fn autostart_runs_the_agent_and_the_menu_shows_it() {
        let plan = plan(Os::Linux, Path::new("/home/ann"));
        let [autostart, menu] = &plan.entries[..] else {
            panic!("two entries on Linux");
        };
        assert!(
            autostart
                .text
                .contains("\nExec=/home/ann/.local/bin/wimp-agent\n")
        );
        assert!(autostart.text.contains("NoDisplay=true"));
        assert!(
            menu.text
                .contains("\nExec=/home/ann/.local/bin/wimp-agent --show\n")
        );
        assert!(!menu.text.contains("NoDisplay"));
    }

    #[test]
    fn paths_are_quoted_where_entries_need_it() {
        let cases = [
            (
                "/home/ann/.local/bin/wimp-agent",
                "/home/ann/.local/bin/wimp-agent",
            ),
            (
                "/home/ann b/bin/wimp-agent",
                "\"/home/ann b/bin/wimp-agent\"",
            ),
            ("/home/$x/bin/wimp-agent", "\"/home/\\$x/bin/wimp-agent\""),
        ];
        for (path, want) in cases {
            assert_eq!(quoted(Path::new(path)), want, "{path}");
        }
    }

    #[test]
    fn the_launch_agent_starts_it_at_login() {
        let plan = plan(Os::MacOs, Path::new("/Users/a&b"));
        let text = &plan.entries[0].text;
        assert!(text.contains(
            "<string>/Users/a&amp;b/Library/Application Support/wimp-agent/wimp-agent</string>"
        ));
        assert!(text.contains("<key>RunAtLoad</key>\n  <true/>"));
    }

    #[test]
    fn directories_are_found_on_the_path() {
        let path = std::env::join_paths(["/usr/bin", "/home/ann/.local/bin"]).expect("a PATH");
        let cases = [("/home/ann/.local/bin", true), ("/home/ann/bin", false)];
        for (dir, want) in cases {
            assert_eq!(on_path(Path::new(dir), &path), want, "{dir}");
        }
    }
}
