#!/usr/bin/env bash
# Build the Lantern Android APK.
#
# Requirements:
#   - Rust (rustup) and cargo-ndk (installed automatically if missing)
#   - Android SDK + NDK (ANDROID_HOME or ANDROID_SDK_ROOT; NDK under $ANDROID_HOME/ndk)
#   - JDK 17+ (JAVA_HOME, or a local install under ~/.jdks or /usr/lib/jvm; auto-detected)
#   - Node.js 20+ (to build the embedded web UI) unless SKIP_WEB=1 and web/dist exists
#
# Usage:
#   scripts/build-android.sh                 # debug APK (signed with the debug key)
#   BUILD_TYPE=release scripts/build-android.sh
#   ANDROID_ABIS="arm64-v8a" scripts/build-android.sh
#   SKIP_WEB=1 scripts/build-android.sh
#
# Output:
#   dist/lantern-android-<build-type>.apk
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export PATH="$HOME/.cargo/bin:$PATH"

BUILD_TYPE="${BUILD_TYPE:-debug}"
ABIS="${ANDROID_ABIS:-arm64-v8a armeabi-v7a x86_64}"
SKIP_WEB="${SKIP_WEB:-0}"

info() { printf '\033[1;36m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33m  !!\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31mError:\033[0m %s\n' "$*" >&2; exit 1; }

case "$BUILD_TYPE" in
    debug|release) ;;
    *) die "BUILD_TYPE must be 'debug' or 'release'" ;;
esac

command -v cargo >/dev/null 2>&1 || die "cargo not found. Install Rust: https://rustup.rs"
command -v rustup >/dev/null 2>&1 || die "rustup not found. Install Rust with rustup so Android targets can be added."

# True when the java binary belongs to JDK 17 or newer.
jdk_is_17_plus() {
    local bin="$1" version
    [ -x "$bin" ] || return 1
    version="$("$bin" -version 2>&1 | sed -n 's/.*version "\([^"]*\)".*/\1/p' | head -n 1)"
    case "$version" in
        1.*) version="${version#1.}" ;;
    esac
    version="${version%%[._+-]*}"
    case "$version" in
        ''|*[!0-9]*) return 1 ;;
    esac
    [ "$version" -ge 17 ]
}

# Locate a local JDK when JAVA_HOME is not set.
if [ -n "${JAVA_HOME:-}" ]; then
    if [ ! -x "$JAVA_HOME/bin/java" ] || [ ! -x "$JAVA_HOME/bin/javac" ]; then
        die "JAVA_HOME is set to '$JAVA_HOME', but it is not a JDK (bin/java or bin/javac is missing)."
    fi
    jdk_is_17_plus "$JAVA_HOME/bin/java" || die "JAVA_HOME points to a Java older than 17: $JAVA_HOME"
    export JAVA_HOME
    export PATH="$JAVA_HOME/bin:$PATH"
else
    for candidate in "$HOME/.jdks/temurin-17" "$HOME/.jdks/"* /usr/lib/jvm/*; do
        if [ -x "$candidate/bin/javac" ] && jdk_is_17_plus "$candidate/bin/java"; then
            export JAVA_HOME="$candidate"
            export PATH="$JAVA_HOME/bin:$PATH"
            info "Using JDK at $JAVA_HOME"
            break
        fi
    done
fi
command -v java >/dev/null 2>&1 || die "JDK 17+ not found. Install JDK 17+ and set JAVA_HOME."
jdk_is_17_plus "$(command -v java)" || die "java on PATH is older than 17. Install JDK 17+ and set JAVA_HOME."

# Locate the Android SDK.
if [ -z "${ANDROID_HOME:-}" ]; then
    if [ -n "${ANDROID_SDK_ROOT:-}" ]; then
        ANDROID_HOME="$ANDROID_SDK_ROOT"
    elif [ -d "$HOME/Android/Sdk" ]; then
        ANDROID_HOME="$HOME/Android/Sdk"
    elif [ -d "$HOME/Library/Android/sdk" ]; then
        ANDROID_HOME="$HOME/Library/Android/sdk"
    elif [ -d "/usr/lib/android-sdk" ]; then
        ANDROID_HOME="/usr/lib/android-sdk"
    else
        die "Android SDK not found. Set ANDROID_HOME (for example \$HOME/Android/Sdk)."
    fi
fi
export ANDROID_HOME
export ANDROID_SDK_ROOT="$ANDROID_HOME"

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
    if [ -d "$ANDROID_HOME/ndk" ]; then
        ANDROID_NDK_HOME="$(find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1)"
    elif [ -d "$ANDROID_HOME/ndk-bundle" ]; then
        ANDROID_NDK_HOME="$ANDROID_HOME/ndk-bundle"
    fi
fi
[ -n "${ANDROID_NDK_HOME:-}" ] && [ -d "$ANDROID_NDK_HOME" ] || die "Android NDK not found. Install an NDK with sdkmanager (e.g. 'ndk;27.0.12077973') or set ANDROID_NDK_HOME."
export ANDROID_NDK_HOME
export NDK_HOME="$ANDROID_NDK_HOME"
info "ANDROID_HOME=$ANDROID_HOME"
info "ANDROID_NDK_HOME=$ANDROID_NDK_HOME"

# Ensure cargo-ndk.
if ! cargo ndk --version >/dev/null 2>&1; then
    info "Installing cargo-ndk"
    cargo install cargo-ndk --locked
fi

# Ensure Rust Android targets.
TARGETS=()
for abi in $ABIS; do
    case "$abi" in
        arm64-v8a) TARGETS+=("aarch64-linux-android") ;;
        armeabi-v7a) TARGETS+=("armv7-linux-androideabi") ;;
        x86_64) TARGETS+=("x86_64-linux-android") ;;
        x86) TARGETS+=("i686-linux-android") ;;
        *) die "Unsupported ABI '$abi' (use arm64-v8a, armeabi-v7a, x86_64 or x86)" ;;
    esac
done
INSTALLED="$(rustup target list --installed)"
for target in "${TARGETS[@]}"; do
    if ! printf '%s\n' "$INSTALLED" | grep -qx "$target"; then
        info "Adding Rust target $target"
        rustup target add "$target"
    fi
done

# Build the web UI so rust-embed packs it into liblantern_android.so.
if [ "$SKIP_WEB" = "1" ] && [ -f web/dist/index.html ]; then
    info "Using existing web/dist (SKIP_WEB=1)"
elif [ -d web ]; then
    if command -v npm >/dev/null 2>&1; then
        info "Building web UI"
        ( cd web && npm ci --no-audit --no-fund && npm run build )
    elif [ -f web/dist/index.html ]; then
        warn "npm not found; using the existing web/dist"
    else
        die "npm is required to build web/dist before building the Android library."
    fi
fi

JNI_DIR="$ROOT/android/app/src/main/jniLibs"
mkdir -p "$JNI_DIR"

NDK_ARGS=()
for abi in $ABIS; do NDK_ARGS+=(-t "$abi"); done

# Always build the Rust library in release mode. The web UI is embedded in the
# library at compile time; a debug build without an embedded UI would look for
# web/dist on the build machine's disk and show an error page on the phone.
# BUILD_TYPE only chooses how the APK is packaged and signed (debug or release).
CARGO_ARGS=(build -p lantern-android --locked --release)

info "Building liblantern_android.so for: $ABIS"
cargo ndk "${NDK_ARGS[@]}" -o "$JNI_DIR" "${CARGO_ARGS[@]}"

for abi in $ABIS; do
    [ -f "$JNI_DIR/$abi/liblantern_android.so" ] || die "Missing $JNI_DIR/$abi/liblantern_android.so after cargo ndk build."
done

# Build the APK.
cd "$ROOT/android"
if [ -x ./gradlew ]; then
    GRADLE=./gradlew
elif command -v gradle >/dev/null 2>&1; then
    GRADLE=gradle
else
    die "No Gradle found. Keep android/gradlew in the repository or install Gradle 8.9+."
fi

if [ "$BUILD_TYPE" = "debug" ]; then
    GRADLE_TASK="assembleDebug"
else
    GRADLE_TASK="assembleRelease"
fi
info "Running $GRADLE $GRADLE_TASK"
"$GRADLE" --no-daemon "$GRADLE_TASK"

APK_DIR="$ROOT/android/app/build/outputs/apk/$BUILD_TYPE"
APK="$(find "$APK_DIR" -maxdepth 1 -name '*.apk' | head -n 1 || true)"
[ -n "$APK" ] || die "Gradle finished but no APK was found in $APK_DIR"

mkdir -p "$ROOT/dist"
OUT="$ROOT/dist/lantern-android-$BUILD_TYPE.apk"
cp -f "$APK" "$OUT"
info "APK ready: $OUT"
INSTALLABLE=1
if [ "$BUILD_TYPE" = "release" ] && [ ! -f "$ROOT/android/keystore.properties" ]; then
    warn "Release APK is unsigned. Create android/keystore.properties (storeFile, storePassword, keyAlias, keyPassword) to sign it."
    INSTALLABLE=0
fi
echo
if [ "$INSTALLABLE" = "1" ]; then
    echo "Install on a connected device:  adb install -r \"$OUT\""
else
    echo "This release APK is unsigned and cannot be installed yet."
    echo "Create android/keystore.properties, then run BUILD_TYPE=release scripts/build-android.sh again."
fi
