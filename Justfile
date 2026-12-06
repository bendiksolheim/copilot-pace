default: check

# Build debug
build:
    cargo build

# Build optimized release binary
build-release:
    cargo build --release

# Single run (pass extra args, e.g. `just run --skip 2026-12-24`)
run *ARGS:
    cargo run -- {{ARGS}}

# Loop mode, every N minutes (default 5)
watch MINUTES="5" *ARGS:
    cargo run --release -- --every {{MINUTES}} {{ARGS}}

# Run all tests
test:
    cargo test

# Coverage summary, fails under 100% (main.rs excluded)
cov:
    cargo llvm-cov --ignore-filename-regex 'src/main\.rs' --fail-under-lines 100

# HTML coverage report
cov-html:
    cargo llvm-cov --ignore-filename-regex 'src/main\.rs' --html --open

# Format code
fmt:
    cargo fmt

# Lint, warnings as errors
lint:
    cargo fmt --check
    cargo clippy --all-targets -- -D warnings

# Everything CI should run
check: lint cov

# Release binary size and biggest contributors
size: build-release
    ls -lh target/release/copilot-pace
    cargo bloat --release -n 15

# Release: bump (patch|minor|major|X.Y.Z), check, commit, tag, push; CI does the rest
release BUMP:
    @scripts/release.sh {{BUMP}}

# Install to ~/.cargo/bin
install:
    cargo install --path .

# Install dev tools
setup:
    cargo install cargo-llvm-cov cargo-bloat
    rustup component add llvm-tools-preview
