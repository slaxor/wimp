// SPDX-License-Identifier: GPL-3.0-only
//! Building an application's bundle in its checkout: the wasm with
//! cargo, the glue with the wasm-bindgen its Cargo.lock names (installed
//! into target/tools when missing), the manifest from
//! `packaging/release.env`, the icon from `packaging/icon.svg`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::bundle::Bundle;
use crate::manifest::Manifest;
use crate::release_env::ReleaseEnv;

const WASM_TARGET: &str = "wasm32-unknown-unknown";
const RELEASE_ENV: &str = "packaging/release.env";
const ICON: &str = "packaging/icon.svg";

/// What `cargo metadata` says about the package that builds the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub version: String,
    /// Its binary: the wasm file and the glue are named after it.
    pub binary: String,
    pub target_dir: PathBuf,
}

/// The package `name` in `cargo metadata --no-deps` output.
pub fn package(metadata: &str, name: &str) -> Result<Package, String> {
    let metadata: serde_json::Value = serde_json::from_str(metadata).map_err(|e| e.to_string())?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata: no packages")?;
    let package = packages
        .iter()
        .find(|p| p["name"] == name)
        .ok_or_else(|| format!("no package {name} in this workspace"))?;
    let binary = package["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| {
            t["kind"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k == "bin"))
        })
        .and_then(|t| t["name"].as_str())
        .ok_or_else(|| format!("package {name} has no binary"))?;
    Ok(Package {
        version: package["version"].as_str().unwrap_or_default().to_owned(),
        binary: binary.to_owned(),
        target_dir: PathBuf::from(metadata["target_directory"].as_str().unwrap_or("target")),
    })
}

/// The version of crate `name` in a Cargo.lock.
pub fn locked_version(lock: &str, name: &str) -> Option<String> {
    locked(lock, name).and_then(|p| p.get("version")?.as_str().map(str::to_owned))
}

/// The commit of the wimp in a Cargo.lock, shortened, when it comes
/// from git.
pub fn wimp_commit(lock: &str) -> Option<String> {
    let source = locked(lock, "wimp")?.get("source")?.as_str()?.to_owned();
    let (_, commit) = source.rsplit_once('#')?;
    Some(commit.chars().take(7).collect())
}

fn locked(lock: &str, name: &str) -> Option<toml::Table> {
    let lock: toml::Table = lock.parse().ok()?;
    lock.get("package")?
        .as_array()?
        .iter()
        .filter_map(|p| p.as_table())
        .find(|p| p.get("name").and_then(|n| n.as_str()) == Some(name))
        .cloned()
}

/// Builds the bundle of the application in `dir`.
pub fn bundle(dir: &Path) -> Result<Bundle, String> {
    let env = ReleaseEnv::parse(&read_text(&dir.join(RELEASE_ENV))?)?;
    let package_name = match env.get("package") {
        Some(package) => package,
        None => env.require("app")?,
    };
    let metadata = run_output(
        Command::new("cargo")
            .args(["metadata", "--format-version", "1", "--no-deps"])
            .current_dir(dir),
    )?;
    let package = package(&metadata, &package_name)?;
    let manifest = Manifest::from_release_env(&env, &package.version)?;
    let icon = fs::read(dir.join(ICON)).map_err(|e| format!("{ICON}: {e}"))?;
    let lock = read_text(&dir.join("Cargo.lock"))?;
    let bindgen_version = locked_version(&lock, "wasm-bindgen")
        .ok_or("no wasm-bindgen in Cargo.lock: is wimp a dependency?")?;
    let bindgen = ensure_bindgen(&package.target_dir, &bindgen_version)?;
    build_wasm(dir, &package_name, wimp_commit(&lock))?;
    let wasm = package
        .target_dir
        .join(WASM_TARGET)
        .join("release")
        .join(format!("{}.wasm", package.binary));
    let out = package.target_dir.join("wimp").join(&manifest.name);
    run(Command::new(&bindgen)
        .args(["--target", "web", "--no-typescript", "--out-dir"])
        .arg(&out)
        .arg(&wasm))?;
    let read = |name: String| fs::read(out.join(&name)).map_err(|e| format!("{name}: {e}"));
    Ok(Bundle {
        manifest,
        js: read(format!("{}.js", package.binary))?,
        wasm: read(format!("{}_bg.wasm", package.binary))?,
        icon,
    })
}

/// The wasm-bindgen of `version`, from target/tools, installed there
/// when it is not.
fn ensure_bindgen(target_dir: &Path, version: &str) -> Result<PathBuf, String> {
    let tools = target_dir.join("tools");
    let bindgen = tools.join("bin").join("wasm-bindgen");
    let have = bindgen.exists()
        && run_output(Command::new(&bindgen).arg("--version"))
            .is_ok_and(|v| v.trim() == format!("wasm-bindgen {version}"));
    if !have {
        eprintln!(
            "cargo-wimp: installing wasm-bindgen {version} into {}",
            tools.display()
        );
        run(Command::new("cargo")
            .args([
                "install",
                "--locked",
                "--version",
                version,
                "wasm-bindgen-cli",
                "--root",
            ])
            .arg(&tools))?;
    }
    Ok(bindgen)
}

/// The release build for the browser; the version from git, as wimp's
/// scripts give it, where the checkout is one.
fn build_wasm(dir: &Path, package: &str, wimp_commit: Option<String>) -> Result<(), String> {
    let mut cargo = Command::new("cargo");
    cargo
        .args([
            "build",
            "--release",
            "--locked",
            "--target",
            WASM_TARGET,
            "--package",
            package,
        ])
        .env("CARGO_PROFILE_RELEASE_STRIP", "false")
        .current_dir(dir);
    if dir.join(".git").exists() {
        let described = run_output(
            Command::new("git")
                .args([
                    "describe", "--tags", "--match", "v[0-9]*", "--always", "--dirty",
                ])
                .current_dir(dir),
        )?;
        let described = described.trim();
        cargo.env(
            "WIMP_APP_VERSION",
            described.strip_prefix('v').unwrap_or(described),
        );
    }
    if let Some(commit) = wimp_commit {
        cargo.env("WIMP_COMMIT", commit);
    }
    run(&mut cargo)
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Runs `command`, its output on ours.
fn run(command: &mut Command) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|e| format!("{}: {e}", name(command)))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{}: {status}", name(command)))
    }
}

/// Runs `command` for its standard output; its errors stay on ours.
fn run_output(command: &mut Command) -> Result<String, String> {
    let output = command
        .output()
        .map_err(|e| format!("{}: {e}", name(command)))?;
    if !output.status.success() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
        return Err(format!("{}: {}", name(command), output.status));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("{}: {e}", name(command)))
}

fn name(command: &Command) -> String {
    command.get_program().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const METADATA: &str = r#"{"target_directory": "/src/rsjson/target", "packages": [
        {"name": "rsjson", "version": "0.1.0", "targets": [{"kind": ["lib"], "name": "rsjson"}]},
        {"name": "rsjson-gui", "version": "0.1.0", "targets": [{"kind": ["bin"], "name": "rsjson"}]}]}"#;

    const LOCK: &str = r#"version = 4

[[package]]
name = "wasm-bindgen"
version = "0.2.130"

[[package]]
name = "wimp"
version = "0.2.11"
source = "git+https://git.int.m11s.de/slaxor/wimp#4e2411ffde4808ae14c09de88e3491f7679d586d"
"#;

    #[test]
    fn the_package_that_builds_the_app() {
        let want = Package {
            version: "0.1.0".into(),
            binary: "rsjson".into(),
            target_dir: "/src/rsjson/target".into(),
        };
        let cases = [
            ("rsjson-gui", Ok(want)),
            ("rsjson", Err("package rsjson has no binary".to_owned())),
            (
                "rsdraw",
                Err("no package rsdraw in this workspace".to_owned()),
            ),
        ];
        for (name, want) in cases {
            assert_eq!(package(METADATA, name), want, "{name}");
        }
    }

    #[test]
    fn versions_and_commits_from_the_lock() {
        assert_eq!(
            locked_version(LOCK, "wasm-bindgen").as_deref(),
            Some("0.2.130")
        );
        assert_eq!(locked_version(LOCK, "serde"), None);
        assert_eq!(wimp_commit(LOCK).as_deref(), Some("4e2411f"));
        let path_wimp = "[[package]]\nname = \"wimp\"\nversion = \"0.2.11\"\n";
        assert_eq!(wimp_commit(path_wimp), None, "wimp from a path");
    }
}
