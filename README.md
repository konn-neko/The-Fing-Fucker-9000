# Lantern

**A Fing Agent alternative written in Rust.** One small binary finds and
identifies every device on your network, watches it over time, runs network
diagnostics, and serves a fast, deeply customisable web UI. Run it on your own
machine (with or without a reverse proxy), or connect agents outbound to a
self-hosted **cloud relay** and reach every network from one portal — no port
forwarding on the agent side.

The repository is `The-Fing-Fucker-9000`; the product, crates and binary are
called **Lantern**.

- **Agent + relay + CLI + embedded web UI** in a single executable.
- **Linux, Windows and Android** (Android APK and Termux); macOS/iOS are planned
  for later.
- **Self-hosted**, **cloud-hosted**, **reverse-proxy friendly**, and
  **STUN/NAT aware** (STUN reports + optional UPnP/NAT-PMP port mapping).
- **Extremely customisable UI**: appearance presets and fine controls, 23 live
  feature flags, five built-in scan profiles plus custom profiles, per-run
  fine-tuning, command palette.
- **Installers** for Linux/Termux and Windows that detect the OS and package
  manager, install network tools, set capabilities, configure a service and
  optional firewall rules.

---

## Features

### Discovery and identification

| Capability | Lantern |
| --- | --- |
| Host discovery | ARP/neighbour table, ICMP ping sweep, TCP connect probing, passive listening |
| Service discovery | mDNS/Bonjour, SSDP/UPnP, NetBIOS |
| Device identity | MAC vendor lookup (built-in OUI database), hostname and reverse DNS, OS guess, model, device-type guess, HTTP title and headers |
| Ports and services | TCP port scanning with top-N, ranges or custom lists; service banners; HTTP fingerprinting; service name mapping |
| Special flags | Gateway, this agent, randomized (locally administered) MAC |
| Scan profiles | `quick`, `balanced`, `deep`, `passive`, `quiet`; duplicate any profile or build custom ones (ports, timing, concurrency, target, discovery methods, banner grab, HTTP fingerprint) |
| One-off tuning | “Fine-tune this run” without saving a profile; save it as a custom profile from the same panel |
| MAC reliability | Late ARP refresh plus a second ping for alive hosts without a MAC, so devices on large subnets get their MAC; stored MAC and ID survive scans that miss the MAC, old IP-only duplicates are merged into the MAC device, and the host itself takes its MAC from the network interface |
| Scheduling | Repeating scans and speed tests, either on an interval or daily at a set `HH:MM` time (agent local time or a fixed UTC offset), with pause/resume and last/next run status |

### Monitoring and organisation

- Persistent device history with new-device and offline/back-online events
  (full auto-scope scans mark missing devices offline). A fresh agent starts
  with a **Background monitor** schedule (Quick scan every 30 minutes, first
  run after 5 minutes) so monitoring works out of the box; edit, pause or
  delete it in Scan center → Schedules. Deleting it keeps it deleted.
- Device drawer: custom name, device type, icon, colour, tags, notes, trust
  (`trusted`, unknown, `ignored`), favourite, wake-on-LAN, forget, event history,
  open ports and 7-day uptime (online percentage and state-change strip).
- Port-change alerts: when an online device opens new ports, Lantern records the
  change and creates a `device.ports` event (also available to webhooks).
- Data retention: optionally delete scans, events (with uptime samples) and
  speed tests older than a set number of days (0 keeps them forever).
- Dashboard: “network pulse” orbit map, online ratio, new-this-week count,
  needs-review count, attention list, trust overview, recent activity, speed
  trend, quick actions and inline network renaming.
- Activity feed with kind/severity filters, unread counts and mark-read/clear.
- Webhooks: per-event subscriptions, optional HMAC-SHA256 signing, payload
  formats for Lantern JSON, Slack, Discord and ntfy, retries (3 attempts: now,
  +2 s, +8 s), delivery history, test delivery and delivery status.

### Diagnostics, STUN/NAT and speed

- Ping, traceroute, DNS (A, AAAA, MX, TXT, NS, CNAME, ALL), TCP port scan,
  WHOIS, Wake-on-LAN — from the UI, the API and the CLI.
- STUN diagnostics against three public servers (Google and Cloudflare):
  mapped public address, mapping consistency and NAT behaviour
  (open internet, cone-like, symmetric-like, UDP blocked).
- STUN and NAT mapping work from the UI, API and CLI, plus optional UPnP IGD
  and NAT-PMP port mapping to publish a self-hosted agent (`--map-port`).
- Speed test: download, upload, ping and jitter with history and trend.
- Network page: agent facts, internet/DNS facts, Wi-Fi details, interface
  table, topology map and all diagnostic tools in one place.

### Anywhere access

- **Self-hosted direct**: bind to LAN (`--bind 0.0.0.0`) or loopback.
- **Reverse proxy**: first-class support for Caddy/Nginx with HTTPS; pass
  `--trust-proxy` and `--public-url`. WebSocket upgrades and forwarded headers
  are handled. Samples are in `deploy/`.
- **Cloud relay**: host the relay anywhere (VPS, Docker, behind TLS proxy) and
  enroll agents with a one-time token. Agents dial out over WebSocket
  (`wss://relay.example.com/relay/v1/agent`); the portal proxies the full UI,
  API and live WebSocket through the tunnel, so agent networks need **no
  inbound ports or router changes**. Tunnel responses stream chunk by chunk,
  and the agent request is cancelled when the browser disconnects.
- Fleet portal: agent cards with OS, local address, public path and NAT type,
  device counts, online state, enroll modal with one-time token and ready
  command, rename, delete, and “Open dashboard” into the agent’s full UI.

### Customisation and usability

- Appearance settings saved in the browser: four presets (Daylight, Midnight,
  Forest dusk, Terminal), light/dark/system themes, accent colours with custom
  hex, corner radius, density, text size, font choice, background style, card
  style, sidebar mode, motion level and custom CSS.
- Feature flags (Settings → Feature flags): 23 flags in four groups — discovery
  and scanning, diagnostics and speed, automation and integrations, interface
  and views. Changes apply immediately in the backend (disabled APIs return
  `403`) and hide the matching UI.
- Command palette (`Ctrl`/`Cmd` + `K`), responsive mobile layout with a drawer
  menu, keyboard-friendly drawers/modals, inline editing, copy buttons and
  clear empty/error states.
- User-friendly defaults: Recommended balanced scan on first run, guided
  first-run admin creation, onboarding empty states, and an offline/retry
  screen when a relay agent is unreachable.

### Security and operations

- Argon2 password hashing, HttpOnly `SameSite=Strict` session cookie,
  first-run setup, CLI password reset, hashed API tokens (`lt_...`) and hashed
  relay enrollment tokens (`lr_...`).
- Token control: API tokens can be full-access or read-only (`GET` only) and
  can expire after 1–3650 days. Browser sessions are listed and can be revoked
  individually. Failed sign-ins are rate-limited per username and per client IP.
- Security headers and CSP for the UI; JSON API responses are `no-store`.
- Full JSON backup export and import (devices, profiles, scans, events, speed
  tests, schedules, webhooks and settings; upsert by ID, nothing deleted);
  Prometheus `/metrics` when enabled; webhook HMAC signing.
- Hardened systemd units, OpenRC service support, Windows service/startup
  support, capability drop-in for non-root raw sockets.
- SQLite storage (bundled, no external database).

---

## Architecture

```
                         ┌─────────────────────────────────────────┐
   Browser ──HTTPS──────▶│  Caddy / Nginx (optional TLS proxy)     │
                         └───────────────┬─────────────────────────┘
                                         │ loopback HTTP + WebSocket
                 ┌───────────────────────▼────────────────────────┐
                 │  lantern serve (agent)                         │
                 │  axum REST + /api/ws + embedded React SPA      │
                 │  scanner · diagnostics · STUN/NAT · scheduler  │
                 │  SQLite · Argon2 auth · webhooks · speedtest   │
                 └───────────────────────┬────────────────────────┘
                                         │ outbound WebSocket (wss://…/relay/v1/agent)
                                         │ bearer enrollment token, no inbound ports
                 ┌───────────────────────▼────────────────────────┐
    Browser ────▶│  lantern relay (cloud relay + fleet portal)    │
    (portal)     │  agent registry · tunnel hub · HTTP/WS proxy   │
                 └────────────────────────────────────────────────┘
```

- The frontend is React 19 + TypeScript + Vite, built into `web/dist` and
  embedded with `rust-embed`, so the agent and relay each ship as one binary.
- The relay has two WebSocket paths: agents dial out to `/relay/v1/agent`; the
  portal bridges `/api/relay/agents/{id}/tunnel-ws` to the agent’s `/api/ws`.
  HTTP calls are proxied at `/api/relay/agents/{id}/proxy/{*path}`.
- STUN is implemented directly (RFC 5389) with no external NAT-test service.
  A STUN report describes how the network behaves; it does not itself relay
  traffic. Use the cloud relay or reverse proxy for remote access.

Repository layout:

```
crates/lantern-core      discovery, identification, scanner, tools, STUN/NAT, DB models
crates/lantern-server    axum API, WebSocket, auth, embedded UI, relay + relay client
crates/lantern-cli       `lantern` binary (serve, relay, scan, diagnostics, enroll, …)
crates/lantern-android   JNI cdylib that runs the agent inside the Android app
web/                     React + TypeScript + Vite web UI
android/                 Android app (Kotlin WebView shell, Gradle project)
deploy/                  systemd units, Caddyfile, Nginx samples
docs/API.md              HTTP API, WebSocket and webhook reference
install.sh, install.ps1  OS-detecting installers
scripts/build-android.sh Android build helper
```

---

## Install

### Linux (and Termux)

```bash
# Agent (default): self-hosted on loopback + service
curl -fsSL https://raw.githubusercontent.com/konn-neko/The-Fing-Fucker-9000/main/install.sh | bash

# Relay with a public HTTPS URL and firewall opened
curl -fsSL https://raw.githubusercontent.com/konn-neko/The-Fing-Fucker-9000/main/install.sh \
  | bash -s -- --mode relay --relay-public-url https://relay.example.com --open-firewall

# From a checkout: build from source (installs compilers, Rust, Node.js)
./install.sh --from-source --mode agent

# Or install a binary you already built
./install.sh --binary ./target/release/lantern --no-service
```

Prebuilt Linux binaries (`lantern-linux-x86_64`) reference no GLIBC symbol
version newer than **glibc 2.28**. They run without loader warnings on Debian
10+, Ubuntu 20.04+, RHEL/Rocky Linux 8+, Debian 12 (glibc 2.36, verified) and
newer glibc-based distributions. Plain `cargo build --release` on a newer
machine (for example Ubuntu 24.04 or Arch) links against that machine's glibc
and can print a `weak version 'GLIBC_2.xx' not found` warning on older
distros; use `scripts/build-linux-release.sh` for release binaries (or the
`cargo zigbuild` command under
[Build from source](#build-from-source-development)).

What `install.sh` does:

1. **Detects the platform** — Linux or Termux, CPU architecture
   (`x86_64`, `aarch64`, `armv7`), init system (systemd, OpenRC or none),
   root/sudo, and the package manager.
2. **Uses the right package manager** — `apt-get` (Debian/Ubuntu), `dnf`/`yum`
   (Fedora/RHEL), `pacman` (Arch), `zypper` (openSUSE), `apk` (Alpine),
   `xbps-install` (Void), or `pkg` (Termux). Installs runtime network tools
   (`iproute2`, `iputils-ping`, `traceroute`, optional `iw` for Wi-Fi details)
   and, for `--from-source`, build tooling (compiler, `pkg-config`, git,
   Node.js, and Rust via the distro or rustup).
3. **Acquires the binary** — downloads a release binary and checks it against
   the release's `SHA256SUMS` file (`--checksum <sha256>` can supply the hash
   directly), uses `--binary`, or builds from source. Termux builds from
   source automatically because Linux glibc binaries do not run there.
4. **Installs and configures networking** — installs to `/usr/local/bin`
   (root), `~/.local/bin` (user) or `$PREFIX/bin` (Termux); grants
   `cap_net_raw,cap_net_admin` with `setcap` where possible so ping/ARP/mDNS
   discovery works without full root; optionally adds `ufw` or `firewalld`
   rules (`--open-firewall`) and prints `nft`/`iptables` hints otherwise.
5. **Creates a service** — a hardened systemd unit as user `lantern`
   (`AmbientCapabilities=CAP_NET_RAW CAP_NET_ADMIN`, `ProtectSystem=strict`,
   only the data directory writable), or a systemd **user** unit for non-root
   installs, or an OpenRC service on Alpine, or a Termux service + boot script
   when `termux-services` / Termux:Boot are present. Otherwise it writes a
   launcher script.
6. **Checks health** — waits for `/api/health` and prints next steps, logs
   command, reverse-proxy note and relay enrollment hint.

Defaults: agent on `127.0.0.1:9000`, data in `/var/lib/lantern` (root) or
`~/.local/share/lantern`; relay on `0.0.0.0:9100`, data in
`/var/lib/lantern-relay`.

Useful flags: `--mode`, `--bind`, `--port`, `--public-url`,
`--relay-public-url`, `--trust-proxy`, `--map-port`, `--open-firewall`,
`--from-source`, `--binary`, `--binary-url`, `--checksum`, `--skip-packages`,
`--no-service`, `--dry-run`, `--help`. Run `./install.sh --help` for all
options.

After installing an agent, open `http://127.0.0.1:9000` and create the admin
account, or pre-seed it with `LANTERN_ADMIN_PASSWORD` in the service
environment (for example `/etc/lantern/agent.env`) before first start.

#### Termux (Android, no root)

1. Install Termux (and optionally Termux:Boot and `termux-services`).
2. Download `install.sh` and run `bash install.sh --mode agent` inside Termux.
   It installs `rust`, `clang`, `nodejs` and network tools with `pkg`, builds
   from source, installs to `$PREFIX/bin/lantern`, writes
   `~/.lantern/run-agent.sh`, and creates a service/boot script if the add-ons
   are present.
3. Open `http://127.0.0.1:9000` in the phone browser (Chrome) and finish setup.
4. Keep Android from stopping Termux: acquire a wake lock (`termux-wake-lock`)
   and disable battery optimisation for Termux.

Raw-socket capabilities are not available in Termux; normal TCP/UDP scanning,
mDNS, HTTP tools, STUN and speed tests work. The native APK gives a more
integrated app experience (see [Android](#android)).

### Windows

Run in PowerShell:

```powershell
# Per-user install (no admin): app in LocalAppData, starts at sign-in
powershell -ExecutionPolicy Bypass -File .\install.ps1

# Windows service for all users (run PowerShell as Administrator)
powershell -ExecutionPolicy Bypass -File .\install.ps1 -Machine

# Relay behind a reverse proxy, with firewall rule
powershell -ExecutionPolicy Bypass -File .\install.ps1 -Mode relay -Bind 127.0.0.1 -TrustProxy -RelayPublicUrl https://relay.example.com

# Build from source (installs Git, Rust, Node.js, MSVC Build Tools via winget/choco/scoop)
powershell -ExecutionPolicy Bypass -File .\install.ps1 -FromSource
```

What `install.ps1` does:

- Detects Windows, x64/ARM64 and the available package manager (`winget`,
  `choco`, `scoop`), used to install prerequisites for source builds.
- Downloads `lantern-windows-x86_64.exe` from GitHub Releases and checks it
  against the release's `SHA256SUMS` file (`-Checksum <sha256>` can supply the
  hash directly), copies `-BinaryPath`, or builds from source. Windows ARM64
  uses `lantern-windows-aarch64.exe` when the release includes it, and builds
  from source otherwise.
- Installs to `%LOCALAPPDATA%\Programs\Lantern` (per-user) or
  `%ProgramFiles%\Lantern` (`-Machine`, admin), data in `%LOCALAPPDATA%\Lantern`
  or `%ProgramData%\Lantern`.
- Elevated installs create a Windows service (`LanternAgent` / `LanternRelay`)
  with automatic restart on failure (`sc.exe failure`); non-admin installs
  create a startup shortcut and launch minimized. `-NoService` only writes a
  `lantern-agent.cmd` / `lantern-relay.cmd` launcher.
- Adds an inbound Windows Firewall rule when binding to a non-loopback address
  or with `-OpenFirewall` (prints the command if not elevated).
- Verifies `http://<bind-host>:<port>/api/health` (loopback for wildcard binds).
- `-Uninstall [-Purge]` removes the service/shortcut, firewall rule, binary and
  (with `-Purge`) the data directory.

`install.ps1` is compatible with Windows PowerShell 5.1 and PowerShell 7.
Use `-DryRun` to preview actions.

### Docker and Docker Compose

```bash
cp .env.example .env        # optional
docker compose up -d --build
```

The image builds the web UI, embeds it into the release binary, and contains
the agent (`serve`) and relay (`relay`) in one image. `docker-compose.yml`
defines both services and binds them to `127.0.0.1:9000` and
`127.0.0.1:9100` for use behind Caddy/Nginx; adjust the port mappings if you
want direct LAN exposure. Data lives in named volumes. If `.env` exists next
to `docker-compose.yml`, Compose passes it into the containers (for example
`LANTERN_ADMIN_PASSWORD`) and uses `LANTERN_RELAY_PUBLIC_URL` for the relay's
public URL. Set `LANTERN_RELAY_PUBLIC_URL=https://relay.example.com` in `.env`
before exposing the relay. This needs Docker Compose v2.24 or newer.

Published images are built on version tags and pushed to the GitHub Container
Registry for `linux/amd64` and `linux/arm64`:

```bash
docker pull ghcr.io/konn-neko/the-fing-fucker-9000:latest
docker run -d --name lantern-agent -p 127.0.0.1:9000:9000 -v lantern-data:/data \
  ghcr.io/konn-neko/the-fing-fucker-9000:latest
```

Standalone build:

```bash
docker build -t lantern:local .
docker run -d --name lantern-agent -p 127.0.0.1:9000:9000 -v lantern-data:/data lantern:local
docker run -d --name lantern-relay -p 127.0.0.1:9100:9100 -v lantern-relay-data:/data \
  lantern:local relay --bind 0.0.0.0 --port 9100 --trust-proxy --public-url https://relay.example.com
```

### Android

Two supported paths:

1. **Native app (APK)** — the full agent runs inside the app process and the
   web UI is shown in a WebView. Build with Android SDK + NDK + JDK 17 +
   Rust. The script finds a local JDK under `~/.jdks` or `/usr/lib/jvm`, the
   SDK at `~/Android/Sdk` and the newest NDK under the SDK when the variables
   are not set:

   ```bash
   export ANDROID_HOME="$HOME/Android/Sdk"
   export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.0.12077973"
   scripts/build-android.sh                       # -> dist/lantern-android-debug.apk
   # The Rust library is always built in release mode so the web UI is
   # embedded in the app; BUILD_TYPE=release only changes APK signing.
   BUILD_TYPE=release scripts/build-android.sh    # signed if android/keystore.properties exists
   "$ANDROID_HOME/platform-tools/adb" install -r dist/lantern-android-debug.apk
   ```

   The script installs `cargo-ndk` and Rust Android targets if needed, builds
   `web/`, cross-compiles `liblantern_android.so` for `arm64-v8a`,
   `armeabi-v7a` and `x86_64`, runs Gradle (wrapper included) and copies the
   APK to `dist/`. The native app also has an optional **Keep running in the
   background** switch (Settings → General → Background running): it starts a
   foreground service with a notification so long scans and scheduled
   monitoring keep running while Lantern is not on screen. See
   [`android/README.md`](android/README.md) for details, permissions and limits.

2. **Termux (CLI agent)** — use `install.sh` as described above. Good for
   always-on monitoring with `termux-services` and Termux:Boot.

### Build from source (development)

Prerequisites: Rust (stable, via rustup), Node.js 20+ (22 LTS recommended).

```bash
# 1. Build the web UI (it gets embedded into the Rust binary)
cd web
npm ci
npm run build
cd ..

# 2. Build the binary
cargo build --release -p lantern-cli
./target/release/lantern --help
```

That binary links against the build machine's glibc. The release Linux binary
references no GLIBC symbol version newer than **glibc 2.28**, so it runs
without loader warnings on Debian 10+, Ubuntu 20.04+, RHEL/Rocky 8+, Debian
12 (verified) and newer. To reproduce it (requires Zig 0.17.1 and
`cargo-zigbuild` 0.25.1; the matching PyPI pins,
`pip install 'cargo-zigbuild==0.25.1' 'ziglang==0.17.1'`, install both):

```bash
cargo zigbuild --release --locked -p lantern-cli --target x86_64-unknown-linux-gnu.2.28
# -> target/x86_64-unknown-linux-gnu/release/lantern
```

Or run `scripts/build-linux-release.sh`: it downloads the pinned Zig and
cargo-zigbuild when they are not on PATH, builds the same way, and fails if
the binary references a GLIBC symbol version newer than 2.28. The CI and
release workflows call this script.

For UI development, run the agent on port 9000 and Vite on 5173:

```bash
./target/debug/lantern --data-dir ./dev-data serve --bind 127.0.0.1 --port 9000
cd web && npm run dev     # proxies /api and /ws to 127.0.0.1:9000
```

The web UI must be built before `cargo build`; `scripts/build-android.sh`,
`install.sh --from-source` and the CI workflows do this automatically.

---

## Running an agent

```bash
lantern serve                      # 127.0.0.1:9000, data in OS user dir
lantern --data-dir /var/lib/lantern serve --bind 127.0.0.1 --port 9000 --trust-proxy --public-url https://lantern.example.com
lantern serve --bind 0.0.0.0 --port 9000          # direct LAN access (HTTP - use a trusted LAN or a proxy)
lantern serve --bind 0.0.0.0 --map-port            # ask the router for a UPnP/NAT-PMP mapping for the port
```

On first visit, the UI asks you to create the admin account. From there:

- **Dashboard** — overview and renaming the network.
- **Devices** — search, filter, sort, grid/list, device drawer.
- **Scan center** — pick a profile, targets, fine-tune, live progress, history,
  profiles and schedules.
- **Network** — facts, topology, interfaces, diagnostics tools, STUN & NAT and
  port mapping.
- **Speed test** — run a test and see history/trend.
- **Activity** — event timeline and webhooks (formats, retries, delivery
  history).
- **Settings** — appearance, feature flags, general (network name, default
  profile, retention days, backup export/import), security (password, API
  tokens with scope and expiry, active sessions), relay connection, about.

---

## Reverse proxy (HTTPS for the web UI)

Put Caddy or Nginx in front of the loopback listener. WebSocket upgrades are
required for live updates (`/api/ws` on the agent; `/relay/v1/agent` and
`/api/relay/agents/{id}/tunnel-ws` on the relay).

Caddy (automatic HTTPS, WebSockets work out of the box) — see
[`deploy/Caddyfile`](deploy/Caddyfile):

```caddyfile
lantern.example.com {
    encode zstd gzip
    reverse_proxy 127.0.0.1:9000
}
```

Nginx — full samples in [`deploy/nginx-agent.conf`](deploy/nginx-agent.conf)
and [`deploy/nginx-relay.conf`](deploy/nginx-relay.conf). Key parts:

```nginx
location / {
    proxy_pass http://127.0.0.1:9000;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $connection_upgrade;   # map $http_upgrade $connection_upgrade
    proxy_read_timeout 3600s;
    proxy_send_timeout 3600s;
    proxy_buffering off;
}
```

Start the agent with `--trust-proxy` so it accepts `X-Forwarded-*` headers
from the local proxy, and `--public-url https://lantern.example.com` so links
are correct. Keep the agent itself bound to `127.0.0.1`. The web UI does not
need to be exposed directly.

The same pattern works for the relay (`--bind 127.0.0.1 --port 9100
--trust-proxy --public-url https://relay.example.com`).

---

## Cloud relay (hosted, no port forwarding)

The relay is the control plane and tunnel server. Agents connect **outbound**
to it over TLS WebSocket, so they work behind NAT, CGNAT and firewalls without
router changes.

### Host the relay

```bash
lantern relay --bind 127.0.0.1 --port 9100 --trust-proxy --public-url https://relay.example.com
# or: lantern relay --bind 0.0.0.0 --port 9100 --public-url https://relay.example.com (TLS proxy in front is still strongly recommended)
```

Docker Compose runs it as `lantern-relay`. Put Caddy/Nginx with TLS in front
(see `deploy/`), or use `install.sh --mode relay --relay-public-url https://relay.example.com --open-firewall`.

Open the portal, create the relay admin account, then:

1. Press **Enroll agent**, enter a name (for example “Home Lab”).
2. Copy the one-time token (`lr_...`) and the generated command:

   ```bash
   lantern enroll --relay wss://relay.example.com --token lr_... --name 'Home Lab'
   lantern serve
   ```

   The relay URL is normalized: `https://relay.example.com`,
   `http://127.0.0.1:9100`, `wss://...` and a full `/relay/v1/agent` path all
   work. The token is stored hashed in the relay database and shown only once.
3. As soon as the agent starts, it dials the relay and its card turns online.
4. Press **Open dashboard** to use the agent’s full web UI inside the portal
   through the tunnel (including live WebSocket updates). You can also enroll
   from the agent UI at **Settings → Relay** by pasting the relay URL and token.

The relay portal shows each agent’s OS, architecture, version, hostname, local
IPs, gateway, public IP / STUN-mapped address, NAT type, device count, online
state and last-seen time.

### Self-hosted vs reverse proxy vs relay

| Need | Use |
| --- | --- |
| Access from the same machine or trusted LAN | `lantern serve` on loopback, or `--bind 0.0.0.0` directly |
| HTTPS web UI on your own domain, no cloud dependency | Reverse proxy (Caddy/Nginx) in front of loopback |
| Access many networks from anywhere, agents behind NAT | Cloud relay (`lantern relay`) + `lantern enroll` |
| Want STUN to verify whether direct connectivity / hole punching is possible | Network → STUN & NAT, or `lantern stun`; optionally `--map-port` for UPnP/NAT-PMP |

STUN diagnostics report your public mapping and NAT behaviour (open internet,
cone-like, symmetric-like, UDP blocked). They do not carry traffic. The relay
is what provides remote access when inbound connections are not possible.

---

## Configuration

Environment variables (a `.env` file in the working directory is loaded
automatically; see [`.env.example`](.env.example)):

| Variable | Used by | Default | Meaning |
| --- | --- | --- | --- |
| `LANTERN_DATA_DIR` | all | OS user data dir | Database and settings directory (`~/.local/share/lantern` on Linux, `%LOCALAPPDATA%\Lantern` on Windows) |
| `LANTERN_BIND` | `serve` | `127.0.0.1` | Listen address for the agent |
| `LANTERN_PORT` | `serve` | `9000` | Agent HTTP/WebSocket port |
| `LANTERN_PUBLIC_URL` | `serve` | unset | Public URL shown in links |
| `LANTERN_RELAY_BIND` | `relay` | `0.0.0.0` | Listen address for the relay |
| `LANTERN_RELAY_PORT` | `relay` | `9100` | Relay HTTP/WebSocket port |
| `LANTERN_RELAY_PUBLIC_URL` | `relay` | unset | Public HTTPS URL used in enroll commands |
| `LANTERN_ADMIN_USER` / `LANTERN_ADMIN_PASSWORD` | `serve`, `relay` | `admin` / unset | Seed the first admin account if no users exist yet |
| `LANTERN_DISABLE_AUTH` | `serve`, `relay` | off | Disable login (`true`; trusted networks/loopback only). CLI: `--no-auth` |
| `LANTERN_NEW_PASSWORD` | `reset-password` | — | New password for the CLI password reset |
| `RUST_LOG` | all | `info` | Log filter |

Useful CLI options:

- `serve`: `--bind`, `--port`, `--trust-proxy`, `--public-url`, `--map-port`,
  `--no-auth`; global `--data-dir`.
- `relay`: `--bind`, `--port`, `--trust-proxy`, `--public-url`, `--no-auth`;
  global `--data-dir`.

Forgot the password? Run on the machine that hosts the agent/relay:

```bash
lantern --data-dir /var/lib/lantern reset-password --username admin --password 'new-long-password'
# or set LANTERN_NEW_PASSWORD instead of --password
```

---

## CLI reference

`lantern` is both the server and a full diagnostic suite. Most diagnostic
commands support `--json`.

| Command | What it does |
| --- | --- |
| `lantern serve` | Run the self-hosted agent + web UI |
| `lantern relay` | Run the cloud relay + fleet portal |
| `lantern enroll --relay <url> --token lr_... [--name <name>]` | Save relay enrollment for this agent |
| `lantern scan [-t <target>] [-p quick\|balanced\|deep\|passive\|quiet] [--ports <spec>] [--json]` | Scan from the terminal |
| `lantern network [--json]` | Interfaces, gateway, DNS, public IP, Wi-Fi, STUN summary |
| `lantern stun [--server host:port ...] [--timeout-ms <ms>] [--json]` | STUN/NAT report |
| `lantern ping <host> [-c <count>] [--json]` | Ping |
| `lantern traceroute <host> [--max-hops <n>] [--json]` | Traceroute / tracepath |
| `lantern dns <name> [--type A\|AAAA\|MX\|TXT\|NS\|CNAME\|ALL] [--json]` | DNS lookup |
| `lantern ports <host> [--ports top:100\|1-1024\|22,80,443] [--timeout-ms <ms>] [--json]` | TCP port scan |
| `lantern whois <domain-or-ip> [--json]` | WHOIS |
| `lantern wol <mac> [--broadcast <addr>] [--json]` | Wake-on-LAN |
| `lantern speedtest [--duration <3-12>] [--json]` | Download/upload/ping/jitter |
| `lantern reset-password --username <name> --password <pw>` | Create or reset admin password |

Examples:

```bash
lantern scan --profile quick --target 192.168.1.0/24
lantern stun
lantern dns example.com --type ALL
lantern ports 192.168.1.1 --ports top:100
lantern --data-dir /var/lib/lantern enroll --relay wss://relay.example.com --token lr_... --name 'Home Lab'
```

---

## Web UI and customisation

- **Appearance** (Settings → Appearance): presets plus controls for theme
  (system/daylight/dusk/midnight), accent colour and custom hex, corner style
  (sharp/soft/round), density (comfortable/compact), text size, font (Manrope
  or system, JetBrains Mono for code), background (plain/gradient/mesh),
  card style, sidebar (expanded/icons), motion (full/reduced), and custom CSS.
  Stored per browser in `localStorage` (`lantern.appearance.v1`) and applied
  instantly through CSS variables on `<html>`.
- **Feature flags** (Settings → Feature flags): network and scanning methods
  (`mdns`, `ssdp`, `netbios`, `ping_sweep`, `port_scanning`, `banner_grab`,
  `http_fingerprint`, `advanced_scan_options`), diagnostics and speed
  (`tool_ping`, `tool_traceroute`, `tool_dns`, `tool_whois`, `tool_portscan`,
  `tool_wol`, `speedtest`, `stun`, `nat_mapping`), automation
  (`schedules`, `webhooks`, `prometheus`, `cloud_relay`) and interface views.
  Toggling a flag immediately updates the backend and the navigation/pages.
- **Scan types**: built-in profiles are read-only but can be duplicated;
  custom profiles let you choose discovery methods, ports, host timeout,
  concurrency, max hosts, per-run target and banner/HTTP fingerprinting.
  “Fine-tune this run” changes one run without saving a profile and can save
  the result as a new profile. The default profile is set in Settings →
  General.
- **Command palette**: `Ctrl+K` / `Cmd+K` for navigation and quick actions.
- **Mobile**: drawer navigation below 980 px, responsive grids/tables, touch
  friendly controls; includes a web app manifest (`manifest.webmanifest`) and
  a favicon for adding to a home screen.

---

## HTTP API and integrations

See [`docs/API.md`](docs/API.md) for every route, request/response shape,
WebSocket frames and webhook headers. Quick examples:

```bash
# Log in with a cookie and call the API
curl -c cookies.txt -H 'Content-Type: application/json' \
  -d '{"username":"admin","password":"your-password"}' \
  http://127.0.0.1:9000/api/auth/login
curl -b cookies.txt http://127.0.0.1:9000/api/dashboard

# Or use an API token from Settings -> Security
curl -H "Authorization: Bearer lt_..." http://127.0.0.1:9000/api/devices
```

Webhook deliveries include `X-Lantern-Event` and `X-Lantern-Delivery`. JSON
deliveries also include `X-Lantern-Signature: sha256=<hex>` (HMAC-SHA256 of the
raw body) when a signing secret is configured. Slack, Discord and ntfy payload
formats are available. Failed deliveries are retried twice (after 2 s and 8 s);
see `docs/API.md` for the backup/import, uptime, retention and schedule fields.

---

## Testing and checks

```bash
# Rust tests (core scanner/STUN/tools/store, server API/auth/relay, Android JNI harness)
cargo test --locked -p lantern-core -p lantern-server -p lantern-android

# Formatting and lints (same as CI)
cargo fmt --all -- --check
cargo clippy --locked -p lantern-core -p lantern-server -p lantern-android -p lantern-cli --all-targets -- -D warnings

# Frontend typecheck and production build
cd web && npm run build

# Installer and script syntax
bash -n install.sh
bash -n scripts/build-android.sh
bash -n scripts/build-linux-release.sh
bash -n scripts/smoke-ui.sh
# install.ps1 is syntax-checked in CI and locally with PowerShell's parser

# Smoke test a built binary (API routes, embedded UI, headless Chrome render)
bash scripts/smoke-ui.sh target/debug/lantern
```

The CI workflow (`.github/workflows/ci.yml`) builds the web UI, checks `cargo
fmt` and `cargo clippy -D warnings`, runs the Rust tests, builds Linux and
Windows release binaries, syntax-checks the installers and scripts, runs the
UI/API smoke test in headless Chrome (`REQUIRE_BROWSER=1`), and builds the
Android debug APK. The release workflow (`.github/workflows/release.yml`)
publishes `lantern-linux-x86_64`, `lantern-linux-aarch64`,
`lantern-linux-armv7`, `lantern-windows-x86_64.exe`,
`lantern-windows-aarch64.exe`, a signed `lantern-android-release.apk` when the
Android signing secrets are configured (otherwise
`lantern-android-debug.apk`) and a `SHA256SUMS` file on version tags. It also
pushes a Docker image for `linux/amd64` and `linux/arm64` to
`ghcr.io/konn-neko/the-fing-fucker-9000`. `install.sh` and `install.ps1`
download `SHA256SUMS` from the same release and refuse to install a binary
whose hash does not match. Android signing secrets: `ANDROID_KEYSTORE_BASE64`,
`ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`.

### What was verified in this environment

- **2026-12-30 update** (all follow-ups and the MAC fix): `cargo test --locked
  -p lantern-core -p lantern-server -p lantern-android` passed (35 core tests
  including MAC-merge, duplicate-cleanup, port-change, status-history and
  delivery-log/prune tests; 19 server tests including export/import roundtrip,
  read-only token enforcement, schedule target clearing with JSON `null` and
  `""`, webhook secret clearing and an end-to-end relay streaming and
  cancellation test; Android JNI harness); `cargo fmt --all --
  --check` and `cargo clippy --locked -p lantern-core -p lantern-server -p
  lantern-android -p lantern-cli --all-targets -- -D warnings` passed; the web
  UI built with `bun run build` (same `tsc --noEmit && vite build` script);
  `scripts/smoke-ui.sh <release binary> --no-browser` passed (health, bootstrap,
  settings, devices, schedules, webhooks, events, UI HTML and JS asset). No
  Chrome/Chromium was installed on the host, so the headless render check ran
  only in CI configuration, not locally. A code review pass also fixed:
  clearing a schedule target and a saved webhook secret, retry behavior for
  test webhooks, webhook delivery pruning, relay cancel/cleanup on client
  disconnect, UTC offset range checks, QEMU setup for the arm64 Docker image,
  and remaining `docs/API.md` drift.
- **MAC fix deployed to the live local agent** (`/home/koneko/.local/bin/lantern`,
  `lantern-agent.service`, port 9000). Root cause: on the `/20` scan the ping
  sweep overflows the kernel neighbour table, so the first ARP read missed
  MACs of hosts found earlier. After adding the late ARP refresh and ping
  retry, a balanced automatic scan of `10.0.0.0/20` (4094 hosts) finished in
  about 85 seconds. Live database before: 94 device rows (50 with MAC, 44
  IP-only rows, 32 online without MAC, 44 `ip:...` IDs, 43 duplicate IP rows).
  After the fix and scans: 51 devices, all 51 with MAC, 0 online without MAC,
  0 `ip:...` IDs, 0 duplicate IPs; the agent's own device received its
  interface MAC (`bc:24:11:33:08:91`). The temporary verification API token
  was deleted afterwards.
- Full Rust workspace build and tests on Linux (`x86_64`), CLI binary with the
  embedded web UI.
- Linux release binary glibc baseline: `scripts/build-linux-release.sh` ran
  end to end without Zig on PATH (it downloaded the checksum-verified pinned
  Zig 0.17.1 and cargo-zigbuild 0.25.1) and built for
  `x86_64-unknown-linux-gnu.2.28`; its newest GLIBC reference is 2.28 and the
  weak `GLIBC_2.39` `pidfd_*` references from the earlier host build are gone
  (that build printed `weak version 'GLIBC_2.39' not found` on Debian 12). On
  a fresh Debian 12.15 VM (glibc 2.36): `lantern --version` exited 0 with
  empty stderr, a `lantern scan --target 127.0.0.1 --profile quick` found
  localhost with SSH open, and normal-mode `install.sh` installs of both relay
  and agent started as enabled systemd services, answered `/api/health`, and
  wrote clean boot journals with no loader warning.
- End-to-end relay flow on Linux: relay + agent processes, enrollment, tunnel
  online, proxied API/UI, and WebSocket tunnel bridge.
- Browser-driven UI checks with headless Chromium at desktop (1440 px) and
  mobile (390 px): all pages, scans, profiles, schedules, device edits,
  webhooks, feature-flag toggle, general rename, export download, API token
  create/revoke, appearance presets, relay portal (login, enroll token create,
  delete, open agent dashboard through the tunnel, dark theme). No console
  errors.
- `install.sh` on Linux: syntax check, dry runs (agent, relay, IPv6 bind,
  relay URL alias), and a real non-root `--binary --no-service` install that
  wrote a launcher; starting that launcher answered `/api/health` and served
  the UI.
- Release binary started from a temporary folder: embedded UI and JS assets
  served, login works, and a fresh data directory seeds one "Background
  monitor" schedule (Quick scan, every 30 minutes). A due schedule was forced
  in the test database and ran a Quick scan of `127.0.0.1` to completion, then
  moved the next run 30 minutes ahead. Missing devices are marked offline after
  full auto-scope scans; deleting the schedule keeps it deleted.
- Android APKs built on Linux with JDK 17 (Temurin 17.0.21.1), Android SDK
  Platform 35, Build-Tools 35.0.0 and NDK 27.0.12077973:
  `scripts/build-android.sh` produced `dist/lantern-android-debug.apk` (about
  28 MB) and, with `BUILD_TYPE=release`, `dist/lantern-android-release.apk`
  (about 28 MB; unsigned without `android/keystore.properties`). Both APKs
  passed signature and alignment checks, including a release APK signed with
  a temporary test keystore through `android/keystore.properties` (APK
  Signature Scheme v2, 16 KB page alignment). Both APKs contain
  `liblantern_android.so` for `arm64-v8a`, `armeabi-v7a` and `x86_64` with the
  JNI entry points, and the native library contains the embedded web UI. The
  script also passed with no Java or Android environment variables set.
- Android debug APK installed and tested end to end on a headless Android 15
  (API 35) x86_64 emulator (`lantern_test` AVD), from a clean install with
  fresh app data: first launch opened the first-run admin screen and created
  the admin account through the phone UI; **Run scan** completed a Balanced
  scan in 8.0 s (5 devices, 7 open ports); the Devices page opened from the
  mobile menu; and a force-stop plus cold start kept the login session, scan
  history and devices. Emulator testing found and fixed an Android 15 startup
  crash in `MainActivity` and removed blocked ARP/route lookups. The final
  build produced no app crashes, app-related system denials, or browser
  console errors. That run used an earlier debug build; the current debug APK
  was re-tested with the background service (below) and passed signature and
  alignment checks.
- Android release APK (`dev.lantern.agent`, non-debuggable, signed with a
  temporary 2048-bit RSA test key) installed and tested end to end on the
  same headless Android 15 (API 35) x86_64 emulator after uninstalling the app
  for fresh data: first launch opened the first-run admin screen and created
  the admin account through the phone UI; **Run scan** completed a Balanced
  scan in 8.1 s (5 devices, 7 open ports); and a force-stop plus cold start
  kept the login session, scan history and devices. The build produced no app
  crashes or ANRs. WebView remote debugging is explicitly turned off for
  release builds in `MainActivity` as defense in depth (it is already off by
  default for non-debuggable apps); on the `userdebug` test emulator image,
  Android ignores that call and always allows WebView DevTools for every app.
- Android optional background service tested end to end on the same headless
  Android 15 (API 35) x86_64 emulator with the debug APK: turning on
  **Settings → General → Background running** asked for notification
  permission and ran `LanternService` in the foreground (`specialUse` type,
  ongoing "Lantern is running" notification with a **Turn off** action); a
  Deep scan started in the UI finished while the app was on the Home screen
  (20.6 s, 5 devices); after swiping Lantern out of recents (task removed,
  activity destroyed) the process, service and notification stayed and a second
  Deep scan finished (20.6 s, same PID); and a one-minute scheduled Quick scan
  started at +61 s and finished at +63 s with the task removed (5 devices,
  6.3 s). Tapping the notification reopened Lantern on the same process;
  **Turn off** stopped the service and notification; with no UI open it also
  stopped the agent, and with the UI open the app kept working and the card
  switched to Off. Returning to the app did not restart a running service
  whose notification was visible.   With notifications revoked, or with only the
  **Background running** channel blocked, the card showed a warning and a
  working **Notification settings** button; allowing notifications again
  re-posted the notification, and a blocked channel did not restart the service
  on resume. The switch survived a force-stop and re-armed the service on the
  next launch. In the screen-off and deep-Doze test (switch on, Lantern not
  exempt from battery optimisation, screen off, battery unplugged, deep idle
  enabled and forced), the foreground service stayed up and the agent kept
  answering; the partial wake lock (`Lantern:scan`) was not held while idle;
  apart from the 34 ms startup window and brief alarm wake-ups, it was held
  only while a scan ran. A Deep scan started through the local
  API with the screen off in forced deep Doze held the lock for its full
  20.2 s (5 devices, 3 open ports) and released it when the scan finished. An
  alarm-woken one-minute schedule in forced deep Doze started 9 ms after its
  due time (7.6 s Quick scan, 5 devices, no error); the lock was held for the
  scan, released when it ended, and the next alarm was set 60 s ahead. With
  the screen off and the app in the background (not forced idle), two
  alarm-woken runs with the agent's scheduler tick shifted past the due time
  started 0.5 s and 2.0 s after due (6.2 s and 7.6 s Quick scans, 5 devices,
  no error), again with the lock held only while each scan ran. The card's
  **Battery optimisation**
  row showed **Limited** with an **Allow** button on a fresh install and added
  a warning while the switch was on. **Allow** opened Android's prompt *Let
  app always run in background?*; **DENY** kept the app limited, and
  **ALLOW** added the app to Android's battery allowlist and changed the row
  to **Allowed** (no warning, no button) when Lantern resumed. That state
  survived a force-stop and cold start, and removing the exemption in the
  system changed the row back to **Limited** with the button (no warning while
  the switch was off). With the switch on and a one-minute schedule, a reboot
  started the app's `BootReceiver`: within 3 s after boot completed the
  foreground service, notification and embedded agent were back without
  opening Lantern (`/api/health` 200), the lock was held for only 34 ms
  during startup and released while idle, and one alarm was set for the next
  run. The scheduled Quick scan started 1.0 s after its due time (6.2 s,
  5 devices, no error), held the lock only for the scan, and set the next
  alarm 60 s ahead. With the switch off, a reboot started
  nothing and the app stayed Off. After a force-stop (with the stopped state
  saved), Android skipped the boot broadcast and nothing started; opening
  Lantern re-armed the service. A reboot in the first few seconds after a
  force-stop can still start the service, because Android saves the stopped
  state a little later. Earlier release APKs, signed with a temporary test
  key (`dev.lantern.agent`), passed the main background flow: fresh setup,
  permission dialog, foreground service and notification after **Allow**, a
  Quick scan started in the UI finished on the Home screen in 6.6 s
  (5 devices, same PID), tapping the notification reopened Lantern, turning
  the switch off stopped the service and notification while the open app kept
  working, and closing the app stopped the agent. The battery-optimisation
  card flow was also checked on a fresh release install: **Limited** with
  **Allow**, warning after the switch was on, **DENY** stayed **Limited**, and
  **ALLOW** switched the card to **Allowed** with the service and
  notification still running; turning the switch off stopped them. A reboot
  with the switch on also restored the release service, notification and
  agent (`/api/health` 200) before the app was opened. On the final release
  build, a fresh install ran with the service in the foreground and no wake
  lock held at idle; a one-minute schedule with the screen off started 1.7 s
  after its due time through the alarm, held `Lantern:scan` for the 5.7 s
  scan (5 devices, no error), released it, and set the next alarm 60 s ahead;
  turning the switch off removed the service, notification, alarm and lock.
  No app crashes or ANRs occurred. The release APK in `dist/` was rebuilt
  unsigned after the test key was removed. The emulator does not put the CPU
  to sleep the way a phone does, so real screen-off CPU sleep and battery use
  still need a device check; to exercise the alarm path, the scheduler tick
  was shifted past the due time so the scan could only start through the
  alarm, and `dumpsys power` lock history was compared with the scan start
  and finish times.

### Not verified here

- **Android outside the x86_64 emulator**: only the debug APK and a release
  APK signed with a temporary test key ran, on Android 15. Physical phones,
  ARM devices, older Android versions and release signing with a real
  production keystore were not tested. Screen-off and forced deep Doze worked
  on the emulator, but the emulator does not suspend the CPU like a phone;
  real CPU sleep, vendor battery managers and battery use still need a
  device check. The battery-optimisation button's fallback screens (system
  list and app info page) were not exercised because the emulator showed the
  direct system prompt. In the main wake-lock, Doze, boot and release runs,
  exact-alarm access (`SCHEDULE_EXACT_ALARM`) was off, so those wake-up alarms
  were inexact (window about 40 s, fired within 2 s on the emulator). A later
  run (debug APK) turned the access on through the card's **Alarms &
  reminders** **Allow** button: the alarm was then exact (`window=0`), and a
  screen-off run and a forced deep Doze run started their scheduled scans
  1.8 s after due (the emulator's wake latency after the alarm fired for the
  due time). Late delivery on a real phone in Doze, with or without the
  access, and the button's app-info fallback screen were not tested. Boot
  restart was tested with the emulator's swipe lock only; delivery after a
  secure lock-screen unlock was not tested.
- **Windows**: no Windows runtime here, so `install.ps1` and the Windows binary
  were not executed. `install.ps1` parses cleanly with the PowerShell 7.4
  parser, and the CI matrix builds/tests the Windows binary; treat first
  Windows use as a test and report issues.
- **New release pipeline jobs and browser smoke check**: CI's fmt, clippy,
  tests, web build and installer checks ran locally, but the new `ui-smoke`
  browser render step, the ARM cross-build jobs, the signed Android release
  APK path and the GHCR Docker publish have not run in GitHub Actions yet (no
  Chrome, Docker, ARM hardware or signing key on this host).
- **macOS and iOS**: not supported yet (planned later), as requested.
- The release workflow is set up to publish Linux `x86_64`, `aarch64` and
  `armv7` binaries (glibc 2.28 baseline), Windows `x86_64` and `aarch64`
  binaries, a signed Android release APK when signing secrets exist, and a
  multi-architecture Docker image on GHCR. Those new release jobs, ARM binaries,
  the signed APK and the GHCR image are not run here (no Docker, no ARM
  hardware, no signing key); check them on the next tag. `install.sh` and
  `install.ps1` fall back to a source build when a prebuilt asset is missing.

---

## Known limits

- Raw ICMP/Wi-Fi quality depends on OS permissions: Linux uses `setcap` or
  systemd `AmbientCapabilities`; ping/traceroute also call the system `ping` /
  `traceroute` / `tracepath` (or `tracert` on Windows) when present.
  Windows Wi-Fi details use `netsh`, Linux uses `iw` or `nmcli`, Android
  restricts Wi-Fi details for normal apps. Android also blocks normal apps
  from reading the ARP/neighbour and route tables, so Lantern skips those
  reads there and relies on ping/TCP probing, mDNS and SSDP; devices found on
  Android have no MAC address and the default gateway is not shown.
- The relay stores agent settings in SQLite and proxies traffic through the
  open WebSocket; it is a single-node relay, not a clustered service.
- Prometheus `/metrics` needs an API token when authentication is enabled.
- The web UI must be built before compiling the Rust binary from source (or use
  a CI/release artifact); a binary built without `web/dist` shows an explanatory
  message.
- Single admin account per agent/relay; API tokens are for automation.
- Android background execution is still subject to battery optimisation
  (Doze). The APK's optional **Keep running in the background** switch
  (Settings → General) runs a `specialUse` foreground service with a
  notification. The service holds a partial wake lock (`Lantern:scan`) only
  while a scan is queued or running (plus brief startup and alarm wake-up
  windows) and releases it when idle, so the phone can sleep between scans.
  For each scheduled scan it sets one wake-up alarm; the
  alarm wakes the CPU, starts the due scan and keeps the lock until the scan
  ends. The app declares `SCHEDULE_EXACT_ALARM` and uses an exact alarm when
  Android allows it. On Android 14+ the **Alarms & reminders** special access
  is off by default, so the alarm is inexact and can be delivered later than
  the due time (window about 40 s to over 3 minutes on the emulator, where
  every inexact test wake-up fired within 2 s). The card shows an **Alarms &
  reminders** row with **Limited** and an **Allow** button while the access is
  off, and a warning while the switch is on; **Allow** opens Android's
  **Alarms & reminders** screen for Lantern, and the row turns **Allowed**
  when you return. With the access on, the alarm is exact (`window=0`), and
  returning to the app re-arms the next alarm with the new timing (Android
  stops the app when the access is revoked; a running background service
  restarts it with an inexact alarm). The card also shows a **Battery
  optimisation** status and, when Android limits Lantern, an **Allow** button
  that opens Android's prompt to let Lantern run without battery optimisation
  (the system battery-optimisation
  list is the fallback). Google Play restricts the direct exemption permission
  (`REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`) to apps whose core function needs
  it. On the emulator, the agent, a running scan and scheduled scans kept going
  with the screen off in forced deep Doze, with or without the exemption; real
  phones can still sleep the CPU or apply vendor battery saving, so use
  **Allow** for always-on, screen-off monitoring. When the switch is on, a
  boot receiver starts the service again after a phone reboot (after the
  first unlock if the phone has a secure lock screen). Android does not send
  that boot message to a force-stopped app; open Lantern once after a
  force-stop to re-arm the service. Publishing on Google Play needs a
  foreground service declaration in Play Console.
- STUN diagnostics do not tunnel traffic; for remote access use a reverse proxy
  or the cloud relay.

## License

MIT — see [`LICENSE`](LICENSE).
