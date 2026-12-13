test:
    cargo test --all-features

doc:
    cargo doc --all-features --no-deps --open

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
