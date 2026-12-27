# SPDX-License-Identifier: GPL-3.0-only
#

apps := "rsdraw rsscore rstext rsfiler rsined"

test:
    cargo test --all-features
    cargo test --package wimp-relay
    cargo test --package wimp-agent

doc:
    cargo doc --all-features --no-deps --open

# The tour of the toolkit, in a window.
demo:
    cargo run --example demo --features winit

# The tour in the browser, served on http://localhost:8000.
demo-web:
    scripts/web.sh --example demo
    python3 -m http.server --directory target/web

# The desktop with the demo on its icon bar, on http://localhost:8080,
# with a relay for shared sessions.
desktop:
    scripts/web.sh --example demo
    rm -rf target/desktop
    cp -r desktop target/desktop
    cp -r target/web target/desktop/wimp-demo
    LISTEN=127.0.0.1:8080 cargo run --package wimp-relay -- --site target/desktop

# Runs programs on this computer for pages in the browser, after asking.
agent *args:
    cargo run --package wimp-agent -- {{ args }}

fmt:
    cargo fmt --all

lint:
    cargo clippy --all-targets -- -D warnings
    cargo clippy --all-targets --all-features -- -D warnings
    cargo clippy --package wimp-relay --all-targets -- -D warnings
    cargo clippy --package wimp-agent --all-targets -- -D warnings

fix:
    cargo clippy --all-targets --all-features --fix --allow-dirty
    cargo fmt --all

# when wimp got changed the apps need to know, so we tell them.
update-apps target=apps:
    #!/usr/bin/env bash
    for r in {{ target }}; do
        (
            cd "../${r}"
            just wimp
            git commit -m "Update Wimp" Cargo.lock outputHashes.json
            git push
        )
    done

# Sets the version: 1.2.3, or the last tag's next major, minor or patch.
bump version='patch':
    scripts/version.sh bump {{ version }}

# Sends wimp to crates.io, as riscwimp; the relay, the agent and cargo-wimp stay here.
publish:
    scripts/publish.sh

# Bumps, commits, tags, pushes branch and tag, and publishes.
release version='patch': lint test && publish
    scripts/publish.sh --dry-run --no-verify
    scripts/version.sh release {{ version }}
