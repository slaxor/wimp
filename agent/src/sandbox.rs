// SPDX-License-Identifier: GPL-3.0-only
//! What a sandboxed program gets to see, with bubblewrap: the system's
//! programs, libraries and fonts to read, a directory with the files of
//! the request to work in, an empty /tmp. No home directory, no other
//! processes, no network. LilyPond needs this: a score may contain code
//! and LilyPond runs it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The program that makes the sandbox.
pub const BWRAP: &str = "bwrap";
/// Where the program works; the directory the agent starts it in.
const WORK: &str = "/work";
/// Shown read-only where they exist: on NixOS and elsewhere.
const SYSTEM: [&str; 9] = [
    "/nix/store",
    "/usr",
    "/bin",
    "/lib",
    "/lib64",
    "/etc/alternatives",
    "/etc/fonts",
    "/etc/static",
    "/run/current-system/sw",
];
const PATH: &str = "/run/current-system/sw/bin:/usr/bin:/bin";

/// The words that run `command` in the sandbox.
pub fn around(command: &[String]) -> Result<Vec<String>, String> {
    let (program, args) = command.split_first().ok_or("an empty command")?;
    let program = find(program).ok_or_else(|| format!("{program} is not installed here"))?;
    let bwrap = find(BWRAP).ok_or("the sandbox needs bubblewrap (bwrap)")?;
    let mut words: Vec<String> = vec![bwrap.display().to_string()];
    let mut add = |more: &[&str]| words.extend(more.iter().map(|&w| w.into()));
    add(&["--unshare-all", "--die-with-parent", "--new-session"]);
    add(&["--cap-drop", "ALL", "--clearenv"]);
    add(&["--setenv", "PATH", PATH, "--setenv", "HOME", "/tmp"]);
    for dir in SYSTEM {
        add(&["--ro-bind-try", dir, dir]);
    }
    add(&["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
    add(&["--bind", ".", WORK, "--chdir", WORK, "--"]);
    add(&[&program.display().to_string()]);
    words.extend(args.iter().cloned());
    Ok(words)
}

/// Where `program` really is: what leads there, a user's profile say, is
/// not in the sandbox.
pub fn find(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        return std::fs::canonicalize(program).ok();
    }
    find_in(program, &std::env::var_os("PATH")?)
}

fn find_in(program: &str, path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .map(|dir| dir.join(program))
        .find(|file| is_program(file))
        .and_then(|file| std::fs::canonicalize(file).ok())
}

#[cfg(unix)]
fn is_program(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(file: &Path) -> bool {
    file.is_file()
}
