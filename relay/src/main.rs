// SPDX-License-Identifier: GPL-3.0-only
//! wimp-relay: `wimp-relay [--site DIR]`, listening on `LISTEN` (default
//! `0.0.0.0:8080`). With `--site`, also serves the files in DIR, for
//! trying out a desktop page without a web server in front.

use std::error::Error;
use std::path::PathBuf;

use wimp_relay::{Limits, router};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let site = site()?;
    let listen = std::env::var("LISTEN").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    eprintln!("wimp-relay: listening on {listen}");
    axum::serve(listener, router(Limits::default(), site.as_deref()))
        .with_graceful_shutdown(stopped())
        .await?;
    Ok(())
}

/// Ctrl-C or SIGTERM, which is what Kubernetes sends.
#[cfg(unix)]
async fn stopped() {
    use tokio::signal::unix::{SignalKind, signal};
    let Ok(mut term) = signal(SignalKind::terminate()) else {
        return tokio::signal::ctrl_c().await.unwrap_or_default();
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

/// Ctrl-C.
#[cfg(not(unix))]
async fn stopped() {
    tokio::signal::ctrl_c().await.unwrap_or_default();
}

fn site() -> Result<Option<PathBuf>, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => Ok(None),
        [flag, dir] if flag == "--site" => Ok(Some(PathBuf::from(dir))),
        _ => Err("usage: wimp-relay [--site DIR]".into()),
    }
}
