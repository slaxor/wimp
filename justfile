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
