test:
    cargo test --all-features

doc:
    cargo doc --all-features --no-deps --open

# The tour of the toolkit, in a window.
demo:
    cargo run --example demo --features winit

# The tour in the browser, served on http://localhost:8000.
demo-web:
    scripts/web.sh --example demo
    python3 -m http.server --directory target/web

# The tour of the toolkit, in a window.
demo:
    cargo run --example demo --features winit

# The tour in the browser, served on http://localhost:8000.
demo-web:
    scripts/web.sh --example demo
    python3 -m http.server --directory target/web

fmt:
    cargo fmt --all

lint:
    cargo clippy --all-targets -- -D warnings
    cargo clippy --all-targets --all-features -- -D warnings

fix:
    cargo clippy --all-targets --all-features --fix --allow-dirty
    cargo fmt --all

# Sets the version in Cargo.toml and Cargo.lock.
bump version:
    scripts/version.sh bump {{version}}

# Bumps, commits, tags v<version>, pushes branch and tag.
release version: lint test
    scripts/version.sh release {{version}}
