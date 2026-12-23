#!/usr/bin/env bash
# Lantern installer for Linux and Termux (Android).
#
# Detects the OS, architecture and package manager, installs the network tools
# Lantern needs, installs the single binary, sets network capabilities, creates
# a service (systemd, OpenRC or Termux service) and optionally opens the
# firewall. It can install a release binary or build from source.
#
# Quick start:
#   curl -fsSL https://raw.githubusercontent.com/konn-neko/The-Fing-Fucker-9000/main/install.sh | bash
#   curl -fsSL .../install.sh | bash -s -- --mode relay --relay-public-url https://relay.example.com
#
# Local:
#   ./install.sh --help
#   ./install.sh --from-source --mode agent
#   ./install.sh --binary ./target/release/lantern --no-service
#
set -euo pipefail

REPO="${LANTERN_REPO:-konn-neko/The-Fing-Fucker-9000}"
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]:-$0}")" >/dev/null 2>&1 && pwd || pwd)"

# ---------------------------------------------------------------------------
# Defaults and options
# ---------------------------------------------------------------------------
MODE="agent"
VERSION="latest"
BIND=""
PORT=""
INSTALL_DIR=""
DATA_DIR=""
PUBLIC_URL=""
RELAY_PUBLIC_URL=""
SERVICE_NAME=""
BINARY_URL="${LANTERN_BINARY_URL:-}"
CHECKSUM=""
LOCAL_BINARY=""
FROM_SOURCE=0
NO_SERVICE=0
TRUST_PROXY=0
MAP_PORT=0
OPEN_FIREWALL=0
SKIP_PACKAGES=0
DRY_RUN=0

info()  { printf '\033[1;36m==>\033[0m %s\n' "$*"; }
ok()    { printf '\033[1;32m  ok\033[0m %s\n' "$*"; }
warn()  { printf '\033[1;33m  !!\033[0m %s\n' "$*" >&2; }
err()   { printf '\033[1;31mError:\033[0m %s\n' "$*" >&2; }
die()   { err "$*"; exit 1; }

usage() {
    cat <<EOF
Lantern installer for Linux and Termux (Android)

Usage: install.sh [options]

Mode:
  --mode agent|relay         Install a self-hosted agent (default) or the cloud relay.
  --version <tag>            Release version to download, e.g. 0.1.0 or latest (default).
  --binary <path>            Use a local lantern binary instead of downloading.
  --binary-url <url>         Download the binary from a custom URL (must serve
                             SHA256SUMS next to it, or use --checksum).
  --checksum <sha256>        Expected SHA-256 hash of the downloaded binary.
                             Default: read from SHA256SUMS (release asset).
  --from-source              Build from source (installs compilers, Rust, Node.js).
  --repo <owner/name>        GitHub repository for releases/source (default: $REPO).

Network:
  --bind <address>           Listen address (default: 127.0.0.1 for agent, 0.0.0.0 for relay).
  --port <port>              Listen port (default: 9000 for agent, 9100 for relay).
  --public-url <url>         Public HTTPS URL of the agent (agent mode; alias of
                             --relay-public-url in relay mode).
  --relay-public-url <url>   Public HTTPS URL of the relay (relay mode).
  --trust-proxy              Trust X-Forwarded-* headers from a reverse proxy on this host.
  --map-port                 Ask the router (UPnP / NAT-PMP) to map the agent port on startup.
  --open-firewall            Open the listen port in ufw or firewalld if present.

Service and paths:
  --install-dir <dir>        Where to put the lantern binary.
  --data-dir <dir>           Where the database lives.
  --service-name <name>      Service name (default: lantern-agent or lantern-relay).
  --no-service               Do not create or start a service.

Other:
  --skip-packages            Do not install OS packages (you manage dependencies).
  --dry-run                  Show what would happen without changing anything.
  -h, --help                 Show this help.

Examples:
  install.sh --mode agent
  install.sh --mode relay --relay-public-url https://relay.example.com --open-firewall
  install.sh --mode agent --trust-proxy --public-url https://lantern.example.com
  curl -fsSL https://raw.githubusercontent.com/$REPO/main/install.sh | bash -s -- --mode agent
EOF
}

parse_args() {
    while [ $# -gt 0 ]; do
        case "$1" in
            --mode) MODE="${2:-}"; shift 2 ;;
            --version) VERSION="${2:-}"; shift 2 ;;
            --bind) BIND="${2:-}"; shift 2 ;;
            --port) PORT="${2:-}"; shift 2 ;;
            --install-dir) INSTALL_DIR="${2:-}"; shift 2 ;;
            --data-dir) DATA_DIR="${2:-}"; shift 2 ;;
            --public-url) PUBLIC_URL="${2:-}"; shift 2 ;;
            --relay-public-url) RELAY_PUBLIC_URL="${2:-}"; shift 2 ;;
            --service-name) SERVICE_NAME="${2:-}"; shift 2 ;;
            --binary) LOCAL_BINARY="${2:-}"; shift 2 ;;
            --binary-url) BINARY_URL="${2:-}"; shift 2 ;;
            --checksum) CHECKSUM="${2:-}"; shift 2 ;;
            --repo) REPO="${2:-}"; shift 2 ;;
            --from-source) FROM_SOURCE=1; shift ;;
            --no-service) NO_SERVICE=1; shift ;;
            --trust-proxy) TRUST_PROXY=1; shift ;;
            --map-port) MAP_PORT=1; shift ;;
            --open-firewall) OPEN_FIREWALL=1; shift ;;
            --skip-packages) SKIP_PACKAGES=1; shift ;;
            --dry-run) DRY_RUN=1; shift ;;
            -h|--help) usage; exit 0 ;;
            *) die "Unknown option: $1 (use --help)" ;;
        esac
    done
    case "$MODE" in agent|relay) ;; *) die "--mode must be 'agent' or 'relay'" ;; esac
    if [ -n "$SERVICE_NAME" ] && ! [[ "$SERVICE_NAME" =~ ^[A-Za-z0-9_.@-]+$ ]]; then
        die "--service-name may only contain letters, digits, dot, underscore, @ and dash"
    fi
    if [ -n "$PORT" ] && ! [[ "$PORT" =~ ^[0-9]+$ && "$PORT" -ge 1 && "$PORT" -le 65535 ]]; then
        die "--port must be a number between 1 and 65535"
    fi
    if [ -n "$LOCAL_BINARY" ] && [ "$FROM_SOURCE" = 1 ]; then
        die "Use either --binary or --from-source, not both."
    fi
    if [ -n "$CHECKSUM" ] && ! [[ "$CHECKSUM" =~ ^[0-9A-Fa-f]{64}$ ]]; then
        die "--checksum must be a 64-character SHA-256 hex digest"
    fi
}

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------
run() {
    if [ "$DRY_RUN" = 1 ]; then
        printf '  [dry-run] %s\n' "$*"
    else
        "$@"
    fi
}

have() { command -v "$1" >/dev/null 2>&1; }

as_root() {
    if [ "$(id -u)" = 0 ]; then
        run "$@"
    elif have sudo; then
        run sudo "$@"
    elif [ "$DRY_RUN" = 1 ]; then
        printf '  [dry-run] (need root) %s\n' "$*"
    else
        die "This step needs root (or sudo): $*"
    fi
}

write_file_as_root() {
    # write_file_as_root <path> <content>
    if [ "$DRY_RUN" = 1 ]; then
        printf '  [dry-run] write %s\n' "$1"
        return 0
    fi
    if [ "$(id -u)" = 0 ]; then
        printf '%s' "$2" > "$1"
    else
        printf '%s' "$2" | sudo tee "$1" >/dev/null
    fi
}

download() {
    # download <url> <dest>
    if have curl; then
        run curl -fL --retry 3 --connect-timeout 15 -o "$2" "$1"
    elif have wget; then
        run wget -q -O "$2" "$1"
    else
        die "curl or wget is required to download files. Install one and retry, or use --from-source."
    fi
}

sha256_of() {
    # sha256_of <file> -> lowercase hex digest
    if have sha256sum; then
        sha256sum "$1" | awk '{print tolower($1)}'
    elif have shasum; then
        shasum -a 256 "$1" | awk '{print tolower($1)}'
    elif have openssl; then
        openssl dgst -sha256 "$1" | awk '{print tolower($NF)}'
    else
        die "No SHA-256 tool found (need sha256sum, shasum or openssl) to verify the download."
    fi
}

verify_sha256() {
    # verify_sha256 <file> <expected-hex> <label>; returns 1 on failure so the caller can clean up
    local file="$1" label="$3" expected actual
    expected="$(printf '%s' "$2" | tr '[:upper:]' '[:lower:]')"
    if ! [[ "$expected" =~ ^[0-9a-f]{64}$ ]]; then
        err "Invalid SHA-256 checksum for $label: '$2'."
        return 1
    fi
    actual="$(sha256_of "$file")" || return 1
    if [ "$actual" != "$expected" ]; then
        err "SHA-256 checksum mismatch for $label. Expected $expected, got $actual. The download may be corrupted or tampered with; nothing was installed."
        return 1
    fi
    ok "SHA-256 verified: $label"
}

fail_clean() {
    # fail_clean <dir> <message...> — remove a temp directory before exiting with an error
    local dir="$1"; shift
    [ -z "$dir" ] || rm -rf "$dir"
    die "$@"
}

checksum_from_file() {
    # checksum_from_file <manifest> <file-name> -> prints the matching digest
    local manifest="$1" name="$2"
    awk -v name="$name" '
        {
            f = $2
            sub(/^\*/, "", f)
            sub(/\r$/, "", f)
            if (f == name) { print tolower($1); exit }
        }
    ' "$manifest"
}

# ---------------------------------------------------------------------------
# Detection
# ---------------------------------------------------------------------------
PLATFORM="linux"
ARCH=""
PM="none"
IS_ROOT=0
INIT="manual"

detect_platform() {
    local raw_os raw_arch
    raw_os="$(uname -s)"
    case "$raw_os" in
        Linux) ;;
        Darwin) die "macOS is not supported yet (planned for later). Nothing was changed." ;;
        MINGW*|MSYS*|CYGWIN*) die "Windows detected. Run install.ps1 in PowerShell instead." ;;
        *) die "Unsupported operating system: $raw_os. Lantern supports Linux, Android (Termux/APK) and Windows." ;;
    esac

    if [ -n "${TERMUX_VERSION:-}" ] || [[ "${PREFIX:-}" == *com.termux* ]]; then
        PLATFORM="termux"
    elif ! [ -d /etc ] && grep -qi android /proc/version 2>/dev/null; then
        die "This looks like Android without Termux. Install the Lantern Android app (see android/README.md) or run this script inside Termux."
    fi

    raw_arch="$(uname -m)"
    case "$raw_arch" in
        x86_64|amd64|x64) ARCH="x86_64" ;;
        aarch64|arm64) ARCH="aarch64" ;;
        armv7l|armv7*|armhf|arm) ARCH="armv7" ;;
        *) die "Unsupported CPU architecture: $raw_arch" ;;
    esac

    [ "$(id -u)" = 0 ] && IS_ROOT=1

    if [ "$PLATFORM" = "termux" ]; then
        PM="pkg"
        INIT="termux"
    else
        if have apt-get; then PM="apt-get"
        elif have dnf; then PM="dnf"
        elif have yum; then PM="yum"
        elif have pacman; then PM="pacman"
        elif have zypper; then PM="zypper"
        elif have apk; then PM="apk"
        elif have xbps-install; then PM="xbps-install"
        else PM="none"
        fi

        if [ -d /run/systemd/system ] && have systemctl; then
            INIT="systemd"
        elif have rc-update && have rc-service; then
            INIT="openrc"
        fi
    fi

}

# ---------------------------------------------------------------------------
# Packages
# ---------------------------------------------------------------------------
pm_packages() {
    # Sets global PKGS array for the requested kind.
    local kind="$1"
    PKGS=()
    case "$PM:$kind" in
        apt-get:runtime) PKGS=(ca-certificates curl iproute2 iputils-ping traceroute) ;;
        apt-get:build)   PKGS=(build-essential pkg-config ca-certificates curl git nodejs npm) ;;
        dnf:runtime)     PKGS=(ca-certificates curl iproute iputils traceroute) ;;
        dnf:build)       PKGS=(gcc gcc-c++ make pkgconf-pkg-config ca-certificates curl git nodejs npm) ;;
        yum:runtime)     PKGS=(ca-certificates curl iproute iputils traceroute) ;;
        yum:build)       PKGS=(gcc gcc-c++ make pkgconfig ca-certificates curl git nodejs npm) ;;
        pacman:runtime)  PKGS=(ca-certificates curl iproute2 iputils traceroute) ;;
        pacman:build)    PKGS=(base-devel pkgconf ca-certificates curl git nodejs npm) ;;
        zypper:runtime)  PKGS=(ca-certificates curl iproute2 iputils traceroute) ;;
        zypper:build)    PKGS=(gcc gcc-c++ make pkg-config ca-certificates curl git nodejs npm) ;;
        apk:runtime)     PKGS=(ca-certificates curl iproute2 iputils traceroute) ;;
        apk:build)       PKGS=(build-base pkgconf ca-certificates curl git nodejs npm) ;;
        xbps-install:runtime) PKGS=(ca-certificates curl iproute2 iputils traceroute) ;;
        xbps-install:build)   PKGS=(base-devel pkg-config ca-certificates curl git nodejs npm) ;;
        pkg:runtime)     PKGS=(ca-certificates iproute2 iputils traceroute) ;;
        pkg:build)       PKGS=(rust clang make pkg-config git nodejs) ;;
        *) PKGS=() ;;
    esac
}

install_packages() {
    local kind="$1"
    if [ "$SKIP_PACKAGES" = 1 ]; then
        info "Skipping OS packages (--skip-packages)"
        return 0
    fi
    if [ "$PM" = "none" ]; then
        warn "No supported package manager found. Install these yourself: ping (iputils), traceroute, iproute2 and the build tools (Rust, Node.js, git, C compiler)."
        return 0
    fi
    pm_packages "$kind"
    [ "${#PKGS[@]}" -eq 0 ] && return 0
    info "Installing packages with $PM ($kind): ${PKGS[*]}"
    case "$PM" in
        apt-get)
            as_root env DEBIAN_FRONTEND=noninteractive apt-get update -qq
            as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends "${PKGS[@]}"
            ;;
        dnf) as_root dnf install -y "${PKGS[@]}" ;;
        yum) as_root yum install -y "${PKGS[@]}" ;;
        pacman) as_root pacman -Sy --noconfirm --needed "${PKGS[@]}" ;;
        zypper) as_root zypper --non-interactive install "${PKGS[@]}" ;;
        apk) as_root apk add --no-cache "${PKGS[@]}" ;;
        xbps-install) as_root xbps-install -Sy "${PKGS[@]}" ;;
        pkg)
            local p
            for p in "${PKGS[@]}"; do
                run pkg install -y "$p" || warn "Could not install Termux package '$p' (continuing)"
            done
            ;;
    esac
    ok "Packages ready"
}

install_optional_packages() {
    [ "$SKIP_PACKAGES" = 1 ] && return 0
    [ "$PLATFORM" = "termux" ] && return 0
    [ "$PM" = "none" ] && return 0
    # Wi-Fi details are a nice extra; never fail the install for them.
    case "$PM" in
        apt-get) run_as_optional env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends iw ;;
        dnf|yum|zypper) run_as_optional "$PM" install -y iw ;;
        pacman) run_as_optional pacman -S --noconfirm --needed iw ;;
        apk) run_as_optional apk add --no-cache iw ;;
        xbps-install) run_as_optional xbps-install -y iw ;;
    esac
}

run_as_optional() {
    if [ "$DRY_RUN" = 1 ]; then
        printf '  [dry-run] (optional) %s\n' "$*"
        return 0
    fi
    if [ "$(id -u)" = 0 ]; then
        "$@" >/dev/null 2>&1 || true
    elif have sudo; then
        sudo "$@" >/dev/null 2>&1 || true
    fi
}

# ---------------------------------------------------------------------------
# Binary acquisition
# ---------------------------------------------------------------------------
asset_name() {
    case "$ARCH" in
        x86_64) echo "lantern-linux-x86_64" ;;
        aarch64) echo "lantern-linux-aarch64" ;;
        armv7) echo "lantern-linux-armv7" ;;
        *) die "Unsupported architecture: $ARCH" ;;
    esac
}

build_from_source() {
    info "Building Lantern from source ($ARCH)"
    install_packages build
    if [ "$PLATFORM" != "termux" ] && ! have cargo; then
        info "Installing Rust with rustup"
        if [ "$DRY_RUN" = 1 ]; then
            printf '  [dry-run] install rustup into $HOME/.cargo\n'
        else
            curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
            # shellcheck disable=SC1090
            [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
            export PATH="$HOME/.cargo/bin:$PATH"
        fi
    fi

    local src_dir=""
    if [ -f "$SCRIPT_DIR/Cargo.toml" ] && [ -d "$SCRIPT_DIR/crates" ]; then
        src_dir="$SCRIPT_DIR"
    else
        have git || die "git is required to clone the source. Install git and retry."
        local tmp
        tmp="$(mktemp -d)"
        src_dir="$tmp/lantern-src"
        info "Cloning https://github.com/$REPO.git"
        if [ "$VERSION" = "latest" ]; then
            run git clone --depth 1 "https://github.com/$REPO.git" "$src_dir"
        else
            local tag="$VERSION"
            [[ "$tag" == v* ]] || tag="v$tag"
            run git clone --depth 1 --branch "$tag" "https://github.com/$REPO.git" "$src_dir"
        fi
    fi

    if [ "$DRY_RUN" = 0 ] && [ ! -d "$src_dir/crates" ]; then
        die "Could not get the Lantern source code."
    fi

    if [ "${SKIP_WEB:-0}" = "1" ] && [ -f "$src_dir/web/dist/index.html" ]; then
        info "Using existing web/dist (SKIP_WEB=1)"
    elif [ -d "$src_dir/web" ]; then
        if have npm; then
            info "Building the web interface (npm ci && npm run build)"
            if [ "$DRY_RUN" = 1 ]; then
                printf '  [dry-run] cd %s/web && npm ci && npm run build\n' "$src_dir"
            else
                ( cd "$src_dir/web" && npm ci --no-audit --no-fund && npm run build ) || die "Web interface build failed. Install Node.js 20+ and retry."
            fi
        elif [ -f "$src_dir/web/dist/index.html" ]; then
            warn "npm not found; using the existing web/dist"
        else
            die "npm is required to build the web interface. Install Node.js 20+ (or copy web/dist/) and retry."
        fi
    fi

    if [ "$DRY_RUN" = 1 ]; then
        printf '  [dry-run] cd %s && cargo build --release --locked -p lantern-cli\n' "$src_dir"
        BIN_SRC="$src_dir/target/release/lantern"
        return 0
    fi
    have cargo || die "cargo not found after installing build tools. Install Rust and retry."
    ( cd "$src_dir" && cargo build --release --locked -p lantern-cli ) || die "Cargo build failed."
    [ -x "$src_dir/target/release/lantern" ] || die "Build finished but target/release/lantern was not found."
    BIN_SRC="$src_dir/target/release/lantern"
    ok "Built $BIN_SRC"
}

fetch_binary() {
    local url asset tag base url_path entry_name checksum_url tmp_dir tmp checksum_tmp expected=""
    if [ -n "$LOCAL_BINARY" ]; then
        [ -f "$LOCAL_BINARY" ] || [ "$DRY_RUN" = 1 ] || die "Local binary not found: $LOCAL_BINARY"
        BIN_SRC="$LOCAL_BINARY"
        ok "Using local binary: $LOCAL_BINARY"
        return 0
    fi
    if [ "$FROM_SOURCE" = 1 ]; then
        build_from_source
        return 0
    fi
    if [ "$PLATFORM" = "termux" ] && [ -z "$BINARY_URL" ]; then
        info "Termux uses Android's own C library, so prebuilt Linux binaries do not run here."
        info "Switching to a source build."
        FROM_SOURCE=1
        build_from_source
        return 0
    fi
    if [ "$ARCH" != "x86_64" ] && [ -z "$BINARY_URL" ]; then
        info "No prebuilt Linux release is published for $ARCH yet. Switching to a source build."
        FROM_SOURCE=1
        build_from_source
        return 0
    fi

    base=""
    if [ -n "$BINARY_URL" ]; then
        url="$BINARY_URL"
        url_path="${url%%\?*}"
        entry_name="${url_path##*/}"
        if [ -z "$entry_name" ]; then
            die "Cannot read a file name from --binary-url $url. Pass --checksum <sha256> or use --binary."
        fi
        if [[ "$url_path" == *"://"* ]] && [[ "${url_path#*://}" != */* ]]; then
            checksum_url=""
        else
            checksum_url="${url_path%/*}/SHA256SUMS"
        fi
    else
        asset="$(asset_name)"
        if [ "$VERSION" = "latest" ]; then
            base="https://github.com/$REPO/releases/latest/download"
        else
            tag="$VERSION"
            [[ "$tag" == v* ]] || tag="v$tag"
            base="https://github.com/$REPO/releases/download/$tag"
        fi
        entry_name="$asset"
        url="$base/$asset"
        checksum_url="$base/SHA256SUMS"
    fi

    if [ "$DRY_RUN" = 0 ]; then
        tmp_dir="$(mktemp -d)"
        tmp="$tmp_dir/lantern"
    else
        tmp_dir=""
        tmp="/dev/null"
    fi
    if [ -n "$CHECKSUM" ]; then
        expected="$CHECKSUM"
    else
        if [ -z "$checksum_url" ]; then
            fail_clean "$tmp_dir" "No SHA256SUMS file can be found for $url. Pass --checksum <sha256>, use --binary for a local file, or build with --from-source."
        fi
        checksum_tmp="$tmp_dir/SHA256SUMS"
        info "Downloading $checksum_url"
        if ! download "$checksum_url" "$checksum_tmp"; then
            fail_clean "$tmp_dir" "Could not download the SHA-256 checksum file ($checksum_url). Pass --checksum <sha256>, use --binary for a local file, or build with --from-source."
        fi
        if [ "$DRY_RUN" = 0 ]; then
            if ! [ -s "$checksum_tmp" ]; then
                fail_clean "$tmp_dir" "The downloaded SHA256SUMS file is empty."
            fi
            expected="$(checksum_from_file "$checksum_tmp" "$entry_name")"
            if [ -z "$expected" ]; then
                fail_clean "$tmp_dir" "No SHA-256 entry for '$entry_name' in $checksum_url."
            fi
        fi
    fi

    info "Downloading $url"
    if ! download "$url" "$tmp"; then
        fail_clean "$tmp_dir" "Download failed. Check that release assets exist, pass --binary-url <url>, or use --from-source."
    fi
    if [ "$DRY_RUN" = 0 ]; then
        if ! [ -s "$tmp" ]; then
            fail_clean "$tmp_dir" "The downloaded binary is empty."
        fi
        if ! verify_sha256 "$tmp" "$expected" "$entry_name"; then
            rm -rf "$tmp_dir"
            exit 1
        fi
    else
        printf '  [dry-run] verify SHA-256 of %s before installing\n' "$entry_name"
    fi
    BIN_SRC="$tmp"
    DOWNLOAD_TMP="$tmp_dir"
    ok "Downloaded"
}

# ---------------------------------------------------------------------------
# Service setup
# ---------------------------------------------------------------------------
systemd_escape() { printf '%s' "$1" | sed 's/%/%%/g'; }

install_systemd_system() {
    local svc="$SERVICE_NAME" unit="/etc/systemd/system/$SERVICE_NAME.service"
    local exec_line caps env_file content
    exec_line="$BIN_PATH --data-dir $DATA_DIR ${APP_FLAGS[*]}"
    exec_line="$(systemd_escape "$exec_line")"

    if ! id -u lantern >/dev/null 2>&1; then
        info "Creating system user 'lantern'"
        as_root useradd --system --no-create-home --home-dir "$DATA_DIR" --shell /usr/sbin/nologin lantern
    fi
    as_root mkdir -p "$DATA_DIR" /etc/lantern
    as_root chown lantern:lantern "$DATA_DIR"
    as_root chmod 750 "$DATA_DIR"

    env_file="/etc/lantern/$MODE.env"
    if [ ! -f "$env_file" ]; then
        content="# Lantern $MODE environment. Read by $SERVICE_NAME.service.
LANTERN_DATA_DIR=$DATA_DIR
# Uncomment to create the first admin account on next start (only if no users exist yet):
# LANTERN_ADMIN_USER=admin
# LANTERN_ADMIN_PASSWORD=change-this-to-a-long-password
"
        write_file_as_root "$env_file" "$content"
        as_root chmod 640 "$env_file"
    fi

    if [ "$MODE" = "agent" ]; then
        caps='# Raw sockets let ping/ARP/mDNS discovery work without full root.
AmbientCapabilities=CAP_NET_RAW CAP_NET_ADMIN
CapabilityBoundingSet=CAP_NET_RAW CAP_NET_ADMIN'
        readonly_paths="ReadWritePaths=$DATA_DIR"
    else
        caps=''
        readonly_paths="ReadWritePaths=$DATA_DIR"
    fi

    content="[Unit]
Description=Lantern $MODE ($SERVICE_NAME)
Documentation=https://github.com/$REPO
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=lantern
Group=lantern
Environment=LANTERN_DATA_DIR=$DATA_DIR
EnvironmentFile=-$env_file
ExecStart=$exec_line
Restart=on-failure
RestartSec=3
NoNewPrivileges=true
$caps

ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
$readonly_paths
ProtectKernelTunables=true
ProtectControlGroups=true
LockPersonality=true

[Install]
WantedBy=multi-user.target
"
    info "Writing $unit"
    write_file_as_root "$unit" "$content"
    as_root systemctl daemon-reload
    as_root systemctl enable --now "$svc.service" || {
        warn "Could not start $svc.service. Check: systemctl status $svc"
        return 1
    }
    wait_health || return 1
}

install_systemd_user() {
    local dir="$HOME/.config/systemd/user" unit="$HOME/.config/systemd/user/$SERVICE_NAME.service"
    local exec_line content
    mkdir -p "$dir" "$DATA_DIR"
    exec_line="$BIN_PATH --data-dir $DATA_DIR ${APP_FLAGS[*]}"
    content="[Unit]
Description=Lantern $MODE ($SERVICE_NAME, user service)
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=$exec_line
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
"
    info "Writing user service $unit"
    if [ "$DRY_RUN" = 1 ]; then
        printf '  [dry-run] write %s\n' "$unit"
    else
        printf '%s' "$content" > "$unit"
    fi
    run systemctl --user daemon-reload
    run systemctl --user enable --now "$SERVICE_NAME.service" || {
        warn "Could not start the user service. Start it manually: systemctl --user start $SERVICE_NAME"
        return 1
    }
    run loginctl enable-linger "$USER" >/dev/null 2>&1 || true
    wait_health || return 1
}

install_openrc() {
    local svc="$SERVICE_NAME" script="/etc/init.d/$SERVICE_NAME"
    local exec_line content
    exec_line="$BIN_PATH --data-dir $DATA_DIR ${APP_FLAGS[*]}"
    if ! id -u lantern >/dev/null 2>&1; then
        info "Creating system user 'lantern'"
        as_root useradd --system --no-create-home --home-dir "$DATA_DIR" --shell /sbin/nologin lantern || true
    fi
    as_root mkdir -p "$DATA_DIR" /etc/lantern
    as_root chown lantern:lantern "$DATA_DIR"
    as_root chmod 750 "$DATA_DIR"
    content="#!/sbin/openrc-run
name=\"Lantern $MODE\"
description=\"Lantern $MODE ($SERVICE_NAME)\"
command=\"$BIN_PATH\"
command_args=\"--data-dir $DATA_DIR ${APP_FLAGS[*]}\"
command_user=\"lantern:lantern\"
command_background=\"yes\"
pidfile=\"/run/$SERVICE_NAME.pid\"
output_log=\"/var/log/$SERVICE_NAME.log\"
error_log=\"/var/log/$SERVICE_NAME.log\"

depend() {
    need net
    after firewall
}
"
    info "Writing OpenRC service $script"
    write_file_as_root "$script" "$content"
    as_root chmod +x "$script"
    as_root rc-update add "$svc" default
    as_root rc-service "$svc" start || {
        warn "Could not start $svc. Check /var/log/$SERVICE_NAME.log"
        return 1
    }
    wait_health || return 1
}

install_manual_script() {
    # No supported service manager: write a small launcher.
    local launcher="$INSTALL_DIR/lantern-$MODE.sh"
    local content
    content="#!/bin/sh
# Start Lantern ($MODE). Created by install.sh.
exec $BIN_PATH --data-dir $DATA_DIR ${APP_FLAGS[*]} \"\$@\"
"
    if [ "$DRY_RUN" = 1 ]; then
        printf '  [dry-run] write %s\n' "$launcher"
    else
        mkdir -p "$INSTALL_DIR" "$DATA_DIR"
        if [ -w "$INSTALL_DIR" ]; then
            printf '%s' "$content" > "$launcher"
            chmod +x "$launcher"
        else
            printf '%s' "$content" | as_root tee "$launcher" >/dev/null
            as_root chmod +x "$launcher"
        fi
    fi
    ok "Start script: $launcher"
    if [ "$NO_SERVICE" = 0 ]; then
        info "No systemd or OpenRC found, so the service was not started automatically."
        info "Start it with: $launcher"
    fi
}

install_termux() {
    local svc="lantern-$MODE" run_script svc_dir boot_dir
    local flags="${APP_FLAGS[*]}"
    run_script="$HOME/.lantern/run-$MODE.sh"
    if [ "$DRY_RUN" = 1 ]; then
        printf '  [dry-run] write %s\n' "$run_script"
    else
        mkdir -p "$HOME/.lantern" "$DATA_DIR"
        cat > "$run_script" <<EOF
#!/data/data/com.termux/files/usr/bin/sh
# Start Lantern ($MODE). Created by install.sh.
termux-wake-lock 2>/dev/null || true
exec $BIN_PATH --data-dir "$DATA_DIR" $flags "\$@"
EOF
        chmod +x "$run_script"
    fi
    ok "Start script: $run_script"

    # termux-services support (optional).
    if [ -d "$PREFIX/etc/sv" ] && have sv-enable; then
        svc_dir="$PREFIX/etc/sv/$svc"
        if [ "$DRY_RUN" = 1 ]; then
            printf '  [dry-run] write %s/run and run sv-enable %s\n' "$svc_dir" "$svc"
        else
            mkdir -p "$svc_dir"
            cat > "$svc_dir/run" <<EOF
#!/data/data/com.termux/files/usr/bin/sh
exec $BIN_PATH --data-dir "$DATA_DIR" $flags 2>&1
EOF
            chmod +x "$svc_dir/run"
            sv-enable "$svc" >/dev/null 2>&1 || true
        fi
        info "Termux service installed. Start it with: sv up $svc   (or sv-enable $svc)"
    fi

    # Termux:Boot support (optional).
    boot_dir="$HOME/.termux/boot"
    if [ -d "$boot_dir" ]; then
        if [ "$DRY_RUN" = 1 ]; then
            printf '  [dry-run] write %s/50-lantern-%s.sh\n' "$boot_dir" "$MODE"
        else
            cat > "$boot_dir/50-lantern-$MODE.sh" <<EOF
#!/data/data/com.termux/files/usr/bin/sh
termux-wake-lock 2>/dev/null || true
exec $BIN_PATH --data-dir "$DATA_DIR" $flags
EOF
            chmod +x "$boot_dir/50-lantern-$MODE.sh"
        fi
        ok "Boot script installed in Termux:Boot"
    fi

    info "Run Lantern now with: $run_script"
    info "Termux stops background apps when Android sleeps. Install Termux:Boot and termux-services, and disable battery optimisation for Termux for 24/7 monitoring."
}

# ---------------------------------------------------------------------------
# Network configuration
# ---------------------------------------------------------------------------
configure_capabilities() {
    [ "$PLATFORM" = "termux" ] && return 0
    if have setcap && [ -f "$BIN_PATH" ]; then
        if [ "$IS_ROOT" = 0 ] && ! have sudo; then
            warn "Skipping raw-socket capabilities (needs root or sudo). Ping and traceroute still work through the system tools."
            return 0
        fi
        info "Granting raw-socket capabilities to $BIN_PATH (cap_net_raw, cap_net_admin)"
        if as_root setcap 'cap_net_raw,cap_net_admin=eip' "$BIN_PATH" 2>/dev/null; then
            ok "Capabilities set"
        else
            warn "Could not set file capabilities (filesystem may not support them). The systemd unit grants them at the service level."
        fi
    fi
}

open_firewall_port() {
    [ "$OPEN_FIREWALL" = 1 ] || return 0
    local port="$PORT" bind_host="$BIND"
    if [ "$bind_host" = "127.0.0.1" ] || [ "$bind_host" = "::1" ]; then
        warn "--open-firewall skipped: $MODE listens on loopback ($bind_host), so the port is not reachable from the network."
        return 0
    fi
    info "Opening TCP port $port in the firewall"
    if have ufw; then
        as_root ufw allow "$port/tcp" comment "Lantern $MODE" || warn "ufw rule failed"
        ok "ufw: allowed $port/tcp"
    elif have firewall-cmd; then
        as_root firewall-cmd --permanent --add-port="$port/tcp" || warn "firewalld rule failed"
        as_root firewall-cmd --reload || true
        ok "firewalld: allowed $port/tcp"
    else
        warn "No ufw or firewalld found. Open TCP port $port yourself, e.g.:"
        warn "  nft add rule inet filter input tcp dport $port accept"
        warn "  iptables -I INPUT -p tcp --dport $port -j ACCEPT"
    fi
}

reverse_proxy_hint() {
    if [ "$MODE" = "agent" ]; then
        cat <<EOF

  Next steps
  ----------
  1. Open http://$PROBE_HOST:$PORT in a browser and create the admin account.
     Or set LANTERN_ADMIN_PASSWORD in the service environment (for example
     /etc/lantern/agent.env) before the first start.
  2. For HTTPS and remote access, put Caddy or Nginx in front (samples in
     deploy/Caddyfile and deploy/nginx-agent.conf). Start the agent with
     --trust-proxy --public-url https://lantern.example.com.
  3. Connect a cloud relay later from Settings -> Relay, or run:
       lantern --data-dir $DATA_DIR enroll --relay wss://relay.example.com --token lr_... --name 'Home Lab'
  4. Service logs:  ${LOG_HINT}
EOF
    else
        cat <<EOF

  Next steps
  ----------
  1. Open http://$PROBE_HOST:$PORT (or your public URL) to create the relay admin.
  2. Put Caddy or Nginx with TLS in front for public hosting (samples in
     deploy/Caddyfile and deploy/nginx-relay.conf). Use --trust-proxy with a
     local reverse proxy and set a real https:// public URL so enroll commands
     print wss://relay.example.com.
  3. Enroll agents from the portal: create an agent, copy the command, run it
     on the agent machine, then start the agent service there.
  4. Relay logs:  ${LOG_HINT}
EOF
        if [ "$BIND" = "0.0.0.0" ] || [ "$BIND" = "::" ]; then
            cat <<EOF

  Note: the relay is listening on all interfaces over plain HTTP right now.
  Use HTTPS in front before sending real enrollment tokens over the internet.
EOF
        fi
    fi
}

wait_health() {
    [ "$DRY_RUN" = 1 ] && return 0
    local url="http://$PROBE_HOST:$PORT/api/health" i
    info "Waiting for $MODE to answer on http://$PROBE_HOST:$PORT"
    for i in $(seq 1 20); do
        if have curl && curl -fsS --max-time 2 "$url" >/dev/null 2>&1; then
            ok "$MODE is running"
            return 0
        elif have wget && wget -q -T 2 -O /dev/null "$url" 2>/dev/null; then
            ok "$MODE is running"
            return 0
        fi
        sleep 0.75
    done
    warn "$MODE did not answer on port $PORT yet."
    case "$INIT" in
        systemd) warn "Check: systemctl status $SERVICE_NAME ; journalctl -u $SERVICE_NAME -n 50" ;;
        openrc) warn "Check: rc-service $SERVICE_NAME status ; cat /var/log/$SERVICE_NAME.log" ;;
    esac
    return 1
}

# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------
BIN_SRC=""
DOWNLOAD_TMP=""
BIN_PATH=""
PROBE_HOST=""
APP_FLAGS=()
PKGS=()
LOG_HINT=""

main() {
    parse_args "$@"
    detect_platform

    info "Lantern installer"
    info "Platform: $PLATFORM ($ARCH) · package manager: $PM · init: $INIT · root: $([ "$IS_ROOT" = 1 ] && echo yes || echo no)"

    # Defaults that depend on mode and privileges.
    if [ "$MODE" = "agent" ]; then
        [ -n "$PORT" ] || PORT=9000
        [ -n "$BIND" ] || BIND="127.0.0.1"
        [ -n "$SERVICE_NAME" ] || SERVICE_NAME="lantern-agent"
    else
        [ -n "$PORT" ] || PORT=9100
        [ -n "$BIND" ] || BIND="0.0.0.0"
        [ -n "$SERVICE_NAME" ] || SERVICE_NAME="lantern-relay"
    fi
    # Accept --public-url as an alias for --relay-public-url in relay mode.
    if [ "$MODE" = "relay" ] && [ -n "$PUBLIC_URL" ] && [ -z "$RELAY_PUBLIC_URL" ]; then
        RELAY_PUBLIC_URL="$PUBLIC_URL"
    fi
    # Host used for local health checks and next-step links (handles wildcard and IPv6 binds).
    PROBE_HOST="$BIND"
    case "$BIND" in
        0.0.0.0) PROBE_HOST="127.0.0.1" ;;
        ::|::0) PROBE_HOST="[::1]" ;;
        *:*) PROBE_HOST="[$BIND]" ;;
    esac

    if [ -z "$INSTALL_DIR" ]; then
        if [ "$PLATFORM" = "termux" ]; then INSTALL_DIR="$PREFIX/bin"
        elif [ "$IS_ROOT" = 1 ]; then INSTALL_DIR="/usr/local/bin"
        else INSTALL_DIR="$HOME/.local/bin"
        fi
    fi
    if [ -z "$DATA_DIR" ]; then
        if [ "$PLATFORM" = "termux" ]; then DATA_DIR="$HOME/.lantern/data"
        elif [ "$IS_ROOT" = 1 ]; then
            if [ "$MODE" = "agent" ]; then DATA_DIR="/var/lib/lantern"; else DATA_DIR="/var/lib/lantern-relay"; fi
        else
            if [ "$MODE" = "agent" ]; then DATA_DIR="$HOME/.local/share/lantern"; else DATA_DIR="$HOME/.local/share/lantern-relay"; fi
        fi
    fi
    [[ "$INSTALL_DIR" == /* ]] || INSTALL_DIR="$PWD/$INSTALL_DIR"
    [[ "$DATA_DIR" == /* ]] || DATA_DIR="$PWD/$DATA_DIR"
    BIN_PATH="$INSTALL_DIR/lantern"

    # Build the flag list for every way of running the service.
    # Agent mode uses the `serve` subcommand; relay mode uses `relay`.
    local subcmd="serve"
    if [ "$MODE" = "relay" ]; then subcmd="relay"; fi
    APP_FLAGS=("$subcmd" --bind "$BIND" --port "$PORT")
    if [ "$MODE" = "agent" ]; then
        if [ "$TRUST_PROXY" = 1 ]; then APP_FLAGS+=(--trust-proxy); fi
        if [ -n "$PUBLIC_URL" ]; then APP_FLAGS+=(--public-url "$PUBLIC_URL"); fi
        if [ "$MAP_PORT" = 1 ]; then APP_FLAGS+=(--map-port); fi
    else
        if [ "$TRUST_PROXY" = 1 ]; then APP_FLAGS+=(--trust-proxy); fi
        if [ -n "$RELAY_PUBLIC_URL" ]; then APP_FLAGS+=(--public-url "$RELAY_PUBLIC_URL"); fi
    fi

    # A service with paths containing spaces cannot be written safely into the unit.
    if [ "$NO_SERVICE" = 0 ] && [ "$INIT" != "manual" ]; then
        case "$BIN_PATH$DATA_DIR" in
            *[[:space:]]*) die "Install and data paths must not contain spaces when installing a service. Use --no-service or choose paths without spaces." ;;
        esac
    fi

    if [ "$DRY_RUN" = 1 ]; then
        info "Dry run — no changes will be made"
    fi

    # 1. Packages and binary.
    install_packages runtime
    install_optional_packages
    fetch_binary

    # 2. Install the binary.
    info "Installing binary to $BIN_PATH"
    if [ "$DRY_RUN" = 0 ]; then
        if [ -w "$INSTALL_DIR" ] || mkdir -p "$INSTALL_DIR" 2>/dev/null; then
            mkdir -p "$INSTALL_DIR"
            if [ -w "$INSTALL_DIR" ]; then
                install -m 0755 "$BIN_SRC" "$BIN_PATH"
            else
                as_root install -m 0755 "$BIN_SRC" "$BIN_PATH"
            fi
        else
            as_root mkdir -p "$INSTALL_DIR"
            as_root install -m 0755 "$BIN_SRC" "$BIN_PATH"
        fi
        [ -n "$DOWNLOAD_TMP" ] && rm -rf "$DOWNLOAD_TMP"
        ok "Installed $BIN_PATH"
        if [ "$PLATFORM" != "termux" ] && [ "$IS_ROOT" = 0 ]; then
            case ":$PATH:" in
                *":$INSTALL_DIR:"*) ;;
                *) warn "$INSTALL_DIR is not in your PATH. Add it with: export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
            esac
        fi
    else
        printf '  [dry-run] install %s -> %s\n' "$BIN_SRC" "$BIN_PATH"
    fi

    # 3. Capabilities and firewall.
    configure_capabilities
    open_firewall_port

    # 4. Service.
    if [ "$NO_SERVICE" = 1 ]; then
        install_manual_script
        LOG_HINT="run the start script manually"
    else
        case "$PLATFORM:$INIT" in
            termux:*) install_termux; LOG_HINT="see the Termux notes above" ;;
            linux:systemd)
                if [ "$IS_ROOT" = 1 ]; then
                    LOG_HINT="journalctl -u $SERVICE_NAME -f"
                    install_systemd_system || exit 1
                elif systemctl --user show-environment >/dev/null 2>&1; then
                    LOG_HINT="journalctl --user -u $SERVICE_NAME -f"
                    install_systemd_user || { warn "Falling back to a start script."; install_manual_script; LOG_HINT="run the start script manually"; }
                else
                    install_manual_script
                    LOG_HINT="run the start script manually"
                fi
                ;;
            linux:openrc)
                if [ "$IS_ROOT" = 1 ]; then
                    LOG_HINT="tail -f /var/log/$SERVICE_NAME.log"
                    install_openrc || exit 1
                else
                    install_manual_script
                    LOG_HINT="run the start script manually"
                fi
                ;;
            *)
                install_manual_script
                LOG_HINT="run the start script manually"
                ;;
        esac
    fi

    reverse_proxy_hint
    printf '\n'
    ok "Lantern $MODE installed."
}

main "$@"
