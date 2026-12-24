// SPDX-License-Identifier: GPL-3.0-only
//! wimp-agent, on the user's computer. In `~/.config/wimp` are the
//! user's own rules (`agent`, optional), what they allowed
//! (`agent.allowed`) and the agent's secret (`agent.key`). Applications
//! bring rules in `wimp/agent.d` of the data directories, `/usr/share`
//! say.

use std::error::Error;
use std::io::{self, ErrorKind, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::{env, fs};

use wimp::program::{AGENT, AgentKey};
use wimp_agent::allowed::Allowed;
use wimp_agent::config::{Config, RULES};
use wimp_agent::install::{self, Entry, Install, Os, RUN_KEY};
use wimp_agent::sandbox::{BWRAP, find};
use wimp_agent::window::choose;
use wimp_agent::{Agent, NO, YES, router};

const USAGE: &str = "usage: wimp-agent [--show | --rules | --install | --uninstall]
  without      run programs for pages in the browser, after asking you
  --show       show what is installed and what you allowed; starts it, too
  --rules      print the rules that come with it; your own go into
               ~/.config/wimp/agent and look the same
  --install    put this file where it stays, start it now and whenever
               you log in; for a downloaded file, packages do this
  --uninstall  undo --install; what you allowed stays";
const ASK: &str = "--ask";

fn main() -> Result<(), Box<dyn Error>> {
    let dir = config_dir().ok_or("no home directory")?;
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => serve(&dir),
        ["--show"] => show(&dir),
        ["--rules"] => {
            print!("{RULES}");
            Ok(())
        }
        ["--install"] => install(),
        ["--uninstall"] => uninstall(),
        [ASK, question] => {
            let allow = choose(question, &["Allow", "Don't allow"])? == 0;
            exit(if allow { YES } else { NO })
        }
        _ => Err(USAGE.into()),
    }
}

#[tokio::main]
async fn serve(dir: &Path) -> Result<(), Box<dyn Error>> {
    config(dir)?;
    let own = dir.to_owned();
    let agent = Agent {
        rules: Box::new(move || config(&own)),
        key: key(&dir.join("agent.key"))?,
        allowed: allowed(dir),
        ask: vec![me()?, ASK.into()],
    };
    let listener = tokio::net::TcpListener::bind(AGENT)
        .await
        .map_err(|e| format!("{AGENT}: {e}"))?;
    eprintln!("wimp-agent: listening on {AGENT}, for this computer only");
    axum::serve(listener, router(agent)).await?;
    Ok(())
}

/// The window behind the entry in the computer's menu.
fn show(dir: &Path) -> Result<(), Box<dyn Error>> {
    let config = config(dir)?;
    if TcpStream::connect(AGENT).is_err() {
        Command::new(me()?).stdin(Stdio::null()).spawn()?;
    }
    let allowed = allowed(dir);
    let list = allowed.list()?;
    let text = overview(dir, &config, &list);
    let buttons: &[&str] = if list.is_empty() {
        &["Close"]
    } else {
        &["Take back", "Close"]
    };
    if choose(&text, buttons)? + 1 < buttons.len() {
        allowed.clear()?;
    }
    Ok(())
}

/// Permissions shown at most, for the window to hold them.
const MOST: usize = 10;

fn overview(dir: &Path, config: &Config, allowed: &[(String, String)]) -> String {
    let mut lines = vec![
        "Runs programs for pages in your browser, after asking you. It listens \
         on this computer only and sends nothing anywhere else."
            .to_owned(),
        " ".into(),
        "Programs it can run:".into(),
    ];
    for (name, title, installed) in config.programs() {
        let missing = if installed { "" } else { " (not installed)" };
        lines.push(format!("- {name}: {title}{missing}"));
    }
    lines.push(" ".into());
    if allowed.is_empty() {
        lines.push("You allowed no page to run anything yet.".into());
    } else {
        lines.push("You allowed:".into());
        let shown = allowed.iter().take(MOST);
        lines.extend(shown.map(|(page, program)| format!("- {page}: {program}")));
        if allowed.len() > MOST {
            lines.push(format!("- and {} more", allowed.len() - MOST));
        }
    }
    lines.push(" ".into());
    lines.push(format!(
        "{} is for rules of your own; agent.allowed next to it lists what you allowed.",
        dir.join("agent").display()
    ));
    lines.join("\n")
}

/// Where `--install` puts things here.
fn install_plan() -> Result<(Os, Install), Box<dyn Error>> {
    let os = Os::this().ok_or("--install knows Linux, macOS and Windows")?;
    let home = match os {
        Os::Windows => env::var_os("LOCALAPPDATA").map(PathBuf::from),
        Os::Linux | Os::MacOs => env::home_dir(),
    };
    Ok((os, install::plan(os, &home.ok_or("no home directory")?)))
}

fn install() -> Result<(), Box<dyn Error>> {
    let (os, plan) = install_plan()?;
    put_binary(&plan.binary)?;
    for entry in &plan.entries {
        write_entry(entry)?;
    }
    if let Some(value) = plan.run_value {
        reg(&[
            "add",
            RUN_KEY,
            "/v",
            value,
            "/t",
            "REG_SZ",
            "/d",
            &format!("\"{}\"", plan.binary.display()),
            "/f",
        ])?;
    }
    println!(
        "wimp-agent is in {} and starts when you log in.",
        plan.binary.display()
    );
    for warning in sandbox_warnings(os) {
        println!("Note: {warning}");
    }
    if let (Os::Linux, Some(dir), Some(path)) = (os, plan.binary.parent(), env::var_os("PATH"))
        && !install::on_path(dir, &path)
    {
        println!(
            "Note: {} is not on your PATH; the menu and the autostart do not need it.",
            dir.display()
        );
    }
    if TcpStream::connect(AGENT).is_ok() {
        println!("One is running already; the new one starts at your next login.");
    } else {
        Command::new(&plan.binary).stdin(Stdio::null()).spawn()?;
        println!("It is running now. wimp-agent --uninstall takes it out again.");
    }
    Ok(())
}

fn uninstall() -> Result<(), Box<dyn Error>> {
    let (_, plan) = install_plan()?;
    for entry in &plan.entries {
        if entry.path.exists() {
            fs::remove_file(&entry.path).map_err(|e| format!("{}: {e}", entry.path.display()))?;
        }
    }
    if let Some(value) = plan.run_value {
        reg(&["delete", RUN_KEY, "/v", value, "/f"])?;
    }
    if plan.binary.exists() {
        fs::remove_file(&plan.binary).map_err(|e| format!("{}: {e}", plan.binary.display()))?;
    }
    println!(
        "wimp-agent no longer starts when you log in; a running one stops when you log out. \
         What you allowed and its key stay in {}.",
        config_dir().unwrap_or_default().display()
    );
    Ok(())
}

/// Copies the running binary to `to`, through a new file and a rename:
/// a running agent keeps the file it started from.
fn put_binary(to: &Path) -> Result<(), Box<dyn Error>> {
    let me = env::current_exe()?;
    if fs::canonicalize(&me).ok() == fs::canonicalize(to).ok() {
        return Ok(());
    }
    let named = |e: io::Error| format!("{}: {e}", to.display());
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(named)?;
    }
    let new = to.with_extension("new");
    fs::copy(&me, &new).map_err(named)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).map_err(named)?;
    }
    fs::rename(&new, to).map_err(named)?;
    Ok(())
}

fn write_entry(entry: &Entry) -> Result<(), Box<dyn Error>> {
    let named = |e: io::Error| format!("{}: {e}", entry.path.display());
    if let Some(dir) = entry.path.parent() {
        fs::create_dir_all(dir).map_err(named)?;
    }
    fs::write(&entry.path, &entry.text).map_err(named)?;
    Ok(())
}

/// Runs Windows' `reg` with `args`.
fn reg(args: &[&str]) -> Result<(), Box<dyn Error>> {
    let status = Command::new("reg").args(args).status()?;
    if !status.success() {
        return Err(format!("reg {}: {status}", args.join(" ")).into());
    }
    Ok(())
}

/// What keeps LilyPond's sandbox from working here.
fn sandbox_warnings(os: Os) -> Vec<String> {
    if os != Os::Linux {
        return vec![
            "there is no sandbox on this system, so LilyPond cannot run; \
                     programs with exact rules (nmap, printing) can."
                .into(),
        ];
    }
    let mut warnings = Vec::new();
    if find(BWRAP).is_none() {
        warnings
            .push("LilyPond's sandbox needs bubblewrap; install its package (bubblewrap).".into());
    }
    let restricted = Path::new("/proc/sys/kernel/apparmor_restrict_unprivileged_userns");
    if restricted.exists() && fs::read_to_string(restricted).is_ok_and(|v| v.trim() == "1") {
        warnings.push(
            "this system makes sandboxes only for programs with an AppArmor profile; \
             the .deb brings one, a downloaded file has none, so LilyPond will not run."
                .into(),
        );
    }
    warnings
}

fn me() -> io::Result<String> {
    Ok(env::current_exe()?.display().to_string())
}

fn allowed(dir: &Path) -> Allowed {
    Allowed::at(dir.join("agent.allowed"))
}

fn config_dir() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(env::home_dir()?.join(".config")))?;
    Some(base.join("wimp"))
}

fn config(dir: &Path) -> Result<Config, String> {
    let mut files = applications_rules();
    let own = dir.join("agent");
    if own.exists() {
        files.push(own);
    }
    Config::load(&files)
}

/// In the order of their names; the first data directory counts most.
fn applications_rules() -> Vec<PathBuf> {
    let dirs = env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut dirs: Vec<PathBuf> = env::split_paths(&dirs).collect();
    dirs.reverse();
    dirs.iter()
        .flat_map(|dir| files_in(&dir.join("wimp/agent.d")))
        .collect()
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let entries =
        fs::read_dir(dir).inspect_err(|e| eprintln!("wimp-agent: {}: {e}", dir.display()));
    let mut files: Vec<PathBuf> = entries
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    files
}

/// The key at `path`, made the first time.
fn key(path: &Path) -> Result<AgentKey, String> {
    let named = |e: io::Error| format!("{}: {e}", path.display());
    match fs::read_to_string(path) {
        Ok(text) => AgentKey::parse(&text).ok_or_else(|| format!("{}: not a key", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let mut random = [0; 32];
            getrandom::fill(&mut random).map_err(|e| e.to_string())?;
            let key = AgentKey::new(random);
            keep(path, &key.to_text()).map_err(named)?;
            Ok(key)
        }
        Err(e) => Err(named(e)),
    }
}

/// Writes a new file only the user can read.
fn keep(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    writeln!(options.open(path)?, "{text}")
}
