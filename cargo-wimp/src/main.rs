// SPDX-License-Identifier: GPL-3.0-only
//! `cargo wimp <command>`; cargo runs it as `cargo-wimp wimp <command>`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: cargo wimp package [--out-dir <dir>]
  package   build the bundle of the application here, <name>-<version>.wimp,
            into dist/ (from packaging/release.env and packaging/icon.svg)";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let args = match args.as_slice() {
        ["wimp", rest @ ..] => rest,
        rest => rest,
    };
    let done = match args {
        ["package"] => package(Path::new("dist")),
        ["package", "--out-dir", dir] => package(Path::new(dir)),
        ["--help" | "-h"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.to_owned()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("cargo-wimp: {why}");
            ExitCode::FAILURE
        }
    }
}

fn package(out_dir: &Path) -> Result<(), String> {
    let bundle = cargo_wimp::build::bundle(Path::new("."))?;
    std::fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let path: PathBuf = out_dir.join(bundle.file_name());
    let bytes = bundle.to_bytes();
    std::fs::write(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let kib = bytes.len().div_ceil(1024);
    println!(
        "{}: {} {} for a desk, {kib} KiB",
        path.display(),
        bundle.manifest.name,
        bundle.manifest.version
    );
    Ok(())
}
