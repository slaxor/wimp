// SPDX-License-Identifier: GPL-3.0-only
//! wimp-agent, started by the user on their own computer. Configuration
//! and key are in `~/.config/wimp`, files `agent` and `agent.key`.

use std::error::Error;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::{env, fs};

use wimp::program::{AGENT, AgentKey};
use wimp_agent::config::Config;
use wimp_agent::router;

const USAGE: &str = "usage: wimp-agent [--key]
  --key  show the key to paste into the page, under Programs";

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let dir = config_dir().ok_or("no home directory")?;
    let key = key(&dir.join("agent.key"))?;
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => serve(config(&dir.join("agent"))?, key).await,
        ["--key"] => {
            println!("{}", key.to_text());
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

async fn serve(config: Config, key: AgentKey) -> Result<(), Box<dyn Error>> {
    let listener = tokio::net::TcpListener::bind(AGENT)
        .await
        .map_err(|e| format!("{AGENT}: {e}"))?;
    eprintln!(
        "wimp-agent: running {} on {AGENT}",
        config.programs().join(", ")
    );
    axum::serve(listener, router(config, key)).await?;
    Ok(())
}

fn config_dir() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(env::home_dir()?.join(".config")))?;
    Some(base.join("wimp"))
}

fn config(path: &Path) -> Result<Config, String> {
    let text = fs::read_to_string(path).map_err(|e| {
        format!(
            "{}: {e}; wimp's README says what goes there",
            path.display()
        )
    })?;
    Config::parse(&text)
        .map_err(|problems| format!("{}:\n  {}", path.display(), problems.join("\n  ")))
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
