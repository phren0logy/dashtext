#!/bin/sh
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
case "$1" in
    iphonesimulator) target=aarch64-apple-ios-sim ;;
    iphoneos) target=aarch64-apple-ios ;;
    *) exit 2 ;;
esac
unset SDKROOT
export IPHONEOS_DEPLOYMENT_TARGET=17.0
cargo build --locked --release --manifest-path ffi/Cargo.toml --target-dir build/rust --target "$target"
mkdir -p "build/$1"
cp "build/rust/$target/release/libdashtext_mobile.a" "build/$1/"
