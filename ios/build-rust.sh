#!/bin/sh
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$HOME/.local/share/mise/shims:/opt/homebrew/bin:$PATH"
case "$1" in
    iphonesimulator) target=aarch64-apple-ios-sim ;;
    iphoneos) target=aarch64-apple-ios ;;
    *) exit 2 ;;
esac
unset SDKROOT
export IPHONEOS_DEPLOYMENT_TARGET=17.0
platform=$1
output=build
if [ "${2:-}" = share ]; then
    output=build/share
    DASHTEXT_PHONE_SYNC=NO
fi
set --
if [ "${DASHTEXT_PHONE_SYNC:-NO}" = YES ]; then
    clang_target=arm64-apple-ios17.0
    if [ "$platform" = iphonesimulator ]; then clang_target=$clang_target-simulator; fi
    export TSN_CC="$(xcrun --sdk "$platform" --find clang)"
    export TSN_CGO_CFLAGS="-target $clang_target -isysroot $(xcrun --sdk "$platform" --show-sdk-path)"
    set -- --features phone-sync
fi
cargo build "$@" --locked --release --manifest-path ffi/Cargo.toml --target-dir "$output/rust" --target "$target"
mkdir -p "$output/$platform"
cp "$output/rust/$target/release/libdashtext_mobile.a" "$output/$platform/"
