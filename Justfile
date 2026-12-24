set dotenv-load
set unstable

# List all available commands
[private]
default:
    @just --list

build *ARGS:
    cargo build {{ ARGS }}

run *ARGS:
    cargo run --release -- {{ ARGS }}

check *ARGS:
    cargo check --workspace --locked --all-targets --all-features {{ ARGS }}

clippy *ARGS:
    cargo clippy --workspace --locked --all-targets --all-features {{ ARGS }} -- -D warnings

# rustfmt and cargo-hawk run on the toolchains pinned under tools/; see devenv.nix.

fmt *ARGS:
    @# stable rustfmt skips the unstable options with a warning and passes --check anyway
    @"${RUSTFMT:-rustfmt}" --version | grep -q nightly || { echo "error: just fmt needs the nightly rustfmt from devenv; run it in devenv shell" >&2; exit 1; }
    cargo fmt --manifest-path "{{ justfile_directory() }}/Cargo.toml" --all {{ ARGS }}

[positional-arguments]
hawk *ARGS:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo hawk check \
        --manifest-path "{{ justfile_directory() }}/Cargo.toml" \
        --target-dir "{{ justfile_directory() }}/target/hawk" \
        -D warnings "$@"

# Run all pre-commit hooks against the repository.
lint *ARGS:
    @just --fmt
    prek run --all-files --show-diff-on-failure --color always {{ ARGS }}

test *ARGS:
    cargo test --workspace --locked --all-features {{ ARGS }}

# Exercise offline draft merging without opening the desktop library.
test-sync:
    cargo test --locked --all-targets --manifest-path tools/sync-pilot/Cargo.toml
    cargo test --locked --manifest-path tools/tailnet-sync/Cargo.toml

# Build a local Arch package without installing it or changing desktop settings.
package-arch:
    mkdir -p target/arch
    cp resources/arch/PKGBUILD target/arch/
    cd target/arch && makepkg --force --clean

# Verify local agent access in a disposable account and library.
[positional-arguments]
test-agent binary="target/release-fast/dashtext":
    python3 tools/test-agent.py "$1"

# Check offline capture, retry and proposal review with disposable libraries.
[positional-arguments]
test-okf binary="target/release-fast/dashtext":
    python3 tools/test-okf-workflow.py "$1"

# Test an existing Linux build under a disposable headless Sway compositor.
[positional-arguments]
test-wayland binary="target/release-fast/dashtext":
    timeout -k 5s 400s tools/test-wayland "$1"

# Verify keyboard input with a second Wayland seat at startup or added later.
[positional-arguments]
test-seats binary="target/primary-seat/release-fast/dashtext":
    timeout -k 5s 60s tools/test-wayland "$1" --seat-before
    timeout -k 5s 60s tools/test-wayland "$1" --seat-after
    timeout -k 5s 60s tools/test-wayland "$1" --seat-named

# Package a clean, committed checkout, including a checksummed AUR recipe.
release-arch:
    tools/arch-release

# Exercise unpacked extensions in disposable Chromium and Firefox profiles.
test-browser:
    uv run --with python-xlib==0.33 python tools/test-browser.py

# Render installed Omarchy themes in both windows on isolated Wayland.
[positional-arguments]
test-themes binary="target/release-fast/dashtext":
    DASHTEXT_TEST_THEMES=1 timeout -k 5s 400s tools/test-wayland "$1"

# Check the desktop installer and Quickshell menu without changing the bar.
test-omarchy:
    python3 tools/omarchy-test.py
    python3 tools/test-update.py
    node --test tools/test-widget.mjs tools/test-widget-languages.mjs
    omarchy plugin validate resources/omarchy/phren0logy.dashtext

# Upgrade an existing user-local installation from this checkout.
upgrade-omarchy: package-arch
    tools/upgrade-omarchy "$(cd target/arch && makepkg --packagelist)"

# Exercise the real Quickshell menu in an isolated desktop session.
[positional-arguments]
test-widget binary="target/release-fast/dashtext":
    timeout -k 5s 90s tools/test-widget-wayland "$1"

# Measure capture startup and windowless resident memory and CPU in headless Sway.
[positional-arguments]
benchmark-desktop binary="target/release-fast/dashtext":
    DASHTEXT_BENCHMARK=1 timeout -k 5s 100s tools/test-wayland "$1"

# Update the third-party licence file after changing dependencies.
[positional-arguments]
licenses *ARGS:
    tools/third-party-licenses "$@"

# Check unsigned browser uploads and Flatpak metadata offline.
test-release:
    python3 tools/test-release.py -v

# Exercise rollback and upgrade from an optional earlier trusted Arch package.
[positional-arguments]
test-upgrade candidate previous="":
    tools/test-upgrade "$1" "$2"
