# List available recipes
default:
    @just --list

# Run the CLI from source
run *ARGS:
    cargo run --locked -- {{ARGS}}

# Build the release binary at target/release
release:
    cargo build --release --locked

# Run the tests
test:
    cargo test --locked

# Format check, lints and tests: the gate for any change
check:
    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo test --locked
