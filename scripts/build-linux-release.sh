#!/usr/bin/env bash
# Build a Linux release binary against the glibc 2.28 baseline.
#
# Supported targets (set TARGET_ARCH):
#   x86_64  (default) -> x86_64-unknown-linux-gnu      -> target/x86_64-unknown-linux-gnu/release/lantern
#   aarch64           -> aarch64-unknown-linux-gnu     -> target/aarch64-unknown-linux-gnu/release/lantern
#   armv7             -> armv7-unknown-linux-gnueabihf -> target/armv7-unknown-linux-gnueabihf/release/lantern
#
# Zig and cargo-zigbuild are downloaded (pinned versions and checksums) when
# they are not on PATH. Cross targets also need their Rust target installed
# (rustup target add aarch64-unknown-linux-gnu).
#
# The binary is checked afterwards: it must not reference any GLIBC symbol
# version newer than the baseline, otherwise older distributions such as
# Debian 12 (glibc 2.36) print loader warnings.
#
# Usage: scripts/build-linux-release.sh [extra cargo zigbuild args...]
# Output: target/<rust-target>/release/lantern
set -euo pipefail

ZIG_VERSION="0.17.1"
ZIG_SHA256="3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a"
CARGO_ZIGBUILD_VERSION="0.25.1"
CARGO_ZIGBUILD_SHA256="58b40e7992d49d967f0f024577d608524ef10dc125ea6edc5aa9ab5828c80ecd"
GLIBC_BASELINE="2.28"
TARGET_ARCH="${TARGET_ARCH:-x86_64}"

case "$TARGET_ARCH" in
    x86_64) TARGET="x86_64-unknown-linux-gnu" ;;
    aarch64) TARGET="aarch64-unknown-linux-gnu" ;;
    armv7) TARGET="armv7-unknown-linux-gnueabihf" ;;
    *)
        echo "Error: unsupported TARGET_ARCH '$TARGET_ARCH' (use x86_64, aarch64 or armv7)." >&2
        exit 1
        ;;
esac
BIN="target/$TARGET/release/lantern"

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]:-$0}")/.." && pwd)"
cd "$ROOT"

if command -v rustup >/dev/null 2>&1; then
    if ! rustup target list --installed 2>/dev/null | grep -qx "$TARGET"; then
        echo "Error: Rust target $TARGET is not installed. Run: rustup target add $TARGET" >&2
        exit 1
    fi
fi

if ! command -v zig >/dev/null 2>&1 || ! command -v cargo-zigbuild >/dev/null 2>&1; then
    TOOLS_DIR="$(mktemp -d)"
    trap 'rm -rf "$TOOLS_DIR"' EXIT
    echo "Downloading Zig $ZIG_VERSION and cargo-zigbuild $CARGO_ZIGBUILD_VERSION..."
    curl -fsSL -o "$TOOLS_DIR/zig.tar.xz" \
        "https://ziglang.org/download/$ZIG_VERSION/zig-x86_64-linux-$ZIG_VERSION.tar.xz"
    echo "$ZIG_SHA256  $TOOLS_DIR/zig.tar.xz" | sha256sum -c -
    tar -xJf "$TOOLS_DIR/zig.tar.xz" -C "$TOOLS_DIR"
    curl -fsSL -o "$TOOLS_DIR/cargo-zigbuild.tar.xz" \
        "https://github.com/rust-cross/cargo-zigbuild/releases/download/v$CARGO_ZIGBUILD_VERSION/cargo-zigbuild-x86_64-unknown-linux-gnu.tar.xz"
    echo "$CARGO_ZIGBUILD_SHA256  $TOOLS_DIR/cargo-zigbuild.tar.xz" | sha256sum -c -
    tar -xJf "$TOOLS_DIR/cargo-zigbuild.tar.xz" -C "$TOOLS_DIR"
    export PATH="$TOOLS_DIR/zig-x86_64-linux-$ZIG_VERSION:$TOOLS_DIR/cargo-zigbuild-x86_64-unknown-linux-gnu:$PATH"
fi

zig_version="$(zig version)"
zigbuild_version="$(cargo-zigbuild --version)"
echo "Using Zig $zig_version and $zigbuild_version"
if [ "$zig_version" != "$ZIG_VERSION" ] || [ "$zigbuild_version" != "cargo-zigbuild $CARGO_ZIGBUILD_VERSION" ]; then
    echo "warning: release builds are pinned to Zig $ZIG_VERSION and cargo-zigbuild $CARGO_ZIGBUILD_VERSION" >&2
fi

echo "Building $BIN (glibc $GLIBC_BASELINE baseline)..."
cargo zigbuild --release --locked -p lantern-cli --target "$TARGET.$GLIBC_BASELINE" "$@"

max_glibc="$(readelf -V "$BIN" | grep -oE 'Name: GLIBC_[0-9.]+' | sed 's/Name: GLIBC_//' | sort -Vu | tail -n 1)"
echo "Highest GLIBC version referenced by $BIN: ${max_glibc:-none}"
if [ -n "$max_glibc" ] && [ "$(printf '%s\n%s\n' "$GLIBC_BASELINE" "$max_glibc" | sort -V | tail -n 1)" != "$GLIBC_BASELINE" ]; then
    echo "Error: $BIN references GLIBC_$max_glibc, newer than the $GLIBC_BASELINE baseline." >&2
    exit 1
fi
echo "OK: $BIN is within the glibc $GLIBC_BASELINE baseline."
