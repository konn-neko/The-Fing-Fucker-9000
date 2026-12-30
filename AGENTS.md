# Notes for AI coding agents

Read this before changing the repository. It summarizes the project, the current
state, how to check changes, and known traps. `README.md` is the user-facing
documentation; `docs/API.md` is the HTTP/WebSocket API reference.

## What this project is

- **Lantern** is a Rust alternative to Fing Agent: local network discovery,
  device history, diagnostics, STUN/NAT reports, speed tests, webhooks, a
  self-hosted React web UI, a cloud relay with a fleet portal, and an Android
  app.
- The repository is `konn-neko/The-Fing-Fucker-9000`. The product, crates, and
  binary are called **Lantern**.
- The repository is **public** (since 2026-12-23). License: MIT.
- Stack: Rust workspace (edition 2021, version 0.1.0), React 19 + TypeScript +
  Vite, SQLite (bundled), Axum, Kotlin Android app, Bash and PowerShell
  installers.

## Repository map

| Path | What lives there |
| --- | --- |
| `crates/lantern-core` | Discovery, identification, scanner, tools, STUN/NAT, DB models and store |
| `crates/lantern-server` | Axum API, WebSocket, auth, embedded UI, relay and relay client |
| `crates/lantern-cli` | `lantern` binary: `serve`, `relay`, `scan`, diagnostics, `enroll`, ... |
| `crates/lantern-android` | JNI library used by the Android app |
| `web/` | React UI; `npm run build` writes `web/dist`, embedded into the binary |
| `android/` | Android app (Kotlin WebView shell, Gradle project) |
| `deploy/` | systemd units, Caddyfile, Nginx samples |
| `docs/API.md` | API, WebSocket and webhook reference |
| `install.sh` / `install.ps1` | Linux/Termux and Windows installers |
| `scripts/build-linux-release.sh` | Linux release build (x86_64, aarch64, armv7) with the glibc 2.28 baseline |
| `scripts/build-android.sh` | Android APK build helper (debug, or signed release with `android/keystore.properties`) |
| `scripts/smoke-ui.sh` | Starts the built agent, checks API routes, served UI and a headless browser render |
| `.github/workflows/` | CI and release pipelines |

The web UI must be built before compiling the Rust binary from source. Without
`web/dist`, the binary shows an explanatory message instead of the UI.

## Current release state (2026-12-30)

- Latest published release is still `v0.1.0` (`86f57f0`) with
  `lantern-linux-x86_64`, `lantern-windows-x86_64.exe`,
  `lantern-android-debug.apk` and `SHA256SUMS`.
- The release workflow now builds `lantern-linux-x86_64`,
  `lantern-linux-aarch64`, `lantern-linux-armv7` (all glibc 2.28 baseline via
  `TARGET_ARCH=<arch> scripts/build-linux-release.sh`),
  `lantern-windows-x86_64.exe`, `lantern-windows-aarch64.exe`, a signed
  `lantern-android-release.apk` when the Android signing secrets are set
  (otherwise `lantern-android-debug.apk`), computes `SHA256SUMS` over whatever
  assets exist, and publishes `ghcr.io/<repo>` (amd64 + arm64) to GHCR.
- Signed Android release secrets: `ANDROID_KEYSTORE_BASE64` (base64 of the
  keystore file), `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`,
  `ANDROID_KEY_PASSWORD`. The workflow writes `android/keystore.properties`
  with an absolute `storeFile` under `$RUNNER_TEMP`.
- `install.sh` maps `x86_64`/`aarch64`/`armv7` to `lantern-linux-<arch>`;
  `install.ps1` maps `x86_64`/`aarch64` to `lantern-windows-<arch>.exe`.
- `install.sh` and `install.ps1` verify downloads against `SHA256SUMS`; local
  `--binary`/`--from-source` skip the check.
- `main` is the default branch. The Freebuff worktree branch
  `freebuff/cross-platform-rust-network-scanner-agent` is kept at the same
  commit as `main`; push to that branch and fast-forward `main` when needed.

## Features added since v0.1.0 (unreleased on 2026-12-30)

- **MAC repair on large scans:** on big subnets (for example `/20`) the ping
  sweep overflows the kernel neighbour table, so the early ARP read misses MACs
  of earlier responders. `scanner.rs` now reads ARP again late in the scan and
  sends a short ping refresh to alive hosts that still have no MAC. On merge,
  `store.rs` keeps the stored MAC and ID when a scan has no MAC, IP-keyed
  records (`ip:...`) migrate to the MAC-keyed device. A scan without a MAC
  prefers the MAC-keyed device at the same IP, and old IP-keyed duplicates at
  that address are absorbed (user fields and events are kept); leftover
  IP-keyed twins are also cleaned when the device is offline during a scan.
  The host's own device takes its MAC from the network interface because ARP
  never lists the local host. Result: devices get their MAC without
  duplicates.
- **Backup/restore:** export includes `schedules` and `webhooks`; new
  `POST /api/import` upserts by ID (no deletions); JSON body limit is 32 MB.
- **Auth hardening:** tokens have `scope` (`full`/`read`) and optional expiry;
  read-only tokens can only call safe `GET` routes; per-IP sign-in throttle
  (30 per 5 minutes, loopback skipped); browser sessions can be listed and
  revoked (`/api/auth/sessions`).
- **Webhooks:** payload `format` (`json`, `slack`, `discord`, `ntfy`), up to 3
  attempts (0/2/8 s delays, 6 s timeout each), delivery log
  (`/api/webhooks/{id}/deliveries`), new events `device.ports` and
  `speedtest.completed`.
- **Scheduling:** schedules have `kind` (`scan`/`speedtest`), optional
  `daily_time` (`HH:MM`) and `utc_offset_minutes` (fixed offset; empty = agent
  local). Scheduled speed tests use an `AtomicBool` guard and emit events.
- **Retention:** `scan_retention_days`, `event_retention_days`,
  `speedtest_retention_days` (0 = keep forever, max 3650), pruned hourly and
  after saving settings.
- **Uptime:** device online/offline transitions are stored in
  `device_status_history`; `GET /api/devices/{id}/uptime?days=7` returns
  `uptime_percent` and samples; the device drawer shows a 7-day uptime bar.
- **Streaming relay:** tunnel frames stream HTTP response bodies
  (`HttpResponseStart`/`Chunk`/`End`, `HttpCancel`); relay waits up to 300 s
  for headers, streams chunks, and cancels the agent request when the client
  disconnects. `state.stream_http` has no total timeout.
- **CI/release:** CI runs `cargo fmt --all -- --check`, `cargo clippy ... --
  -D warnings`, Rust tests, web build, installer checks, Android debug APK and
  a `ui-smoke` job (`scripts/smoke-ui.sh`, headless Chrome render).
- **Docs:** `docs/API.md` is updated for all of the above (`SameSite=Strict`,
  export/import, scopes/sessions, uptime, webhook formats/retries/deliveries,
  schedule fields, retention, streaming relay timeouts, 32 MB body limit).

## Checks to run

Run the smallest check that covers your change:

```bash
# Rust tests (core scanner/STUN/tools/store, server API/auth/relay, Android JNI harness)
cargo test --locked -p lantern-core -p lantern-server -p lantern-android

# Formatting and lints (same as CI)
cargo fmt --all -- --check
cargo clippy --locked -p lantern-core -p lantern-server -p lantern-android -p lantern-cli --all-targets -- -D warnings

# Frontend typecheck and production build
cd web && npm run build

# Installer and script syntax
bash -n install.sh scripts/build-android.sh scripts/build-linux-release.sh scripts/smoke-ui.sh

# Smoke test a built binary (API routes, embedded UI, headless browser render)
bash scripts/smoke-ui.sh target/debug/lantern
```

- `scripts/smoke-ui.sh` needs Chrome/Chromium for the render check; pass
  `--no-browser` to check only API/HTML, or set `REQUIRE_BROWSER=1` to fail
  when no browser exists (CI sets it).
- `install.ps1` is syntax-checked in CI with PowerShell's parser; there is no
  Windows runtime on the development host, so it is not executed there.
- Linux release binaries: run `TARGET_ARCH=x86_64|aarch64|armv7 bash
  scripts/build-linux-release.sh`. It downloads checksum-verified Zig 0.17.1
  and cargo-zigbuild 0.25.1 when missing, builds with `cargo zigbuild --target
  <target>.2.28`, and fails if the binary references a GLIBC symbol newer than
  2.28. Non-host targets need `rustup target add <target>` first. Do not
  replace this with a plain `cargo build --release` for release assets.
- CI (`.github/workflows/ci.yml`) runs on pushes to `main` and pull requests:
  Rust tests, fmt, clippy, Linux (glibc 2.28) and Windows builds, installer
  checks, UI smoke test, and an Android debug APK. The release workflow runs on
  tags matching `v*` (or manual dispatch with a tag).
- To cut a new release: update versions if needed, commit, push the tag (for
  example `git tag -a v0.2.0 -m "..." && git push origin v0.2.0`), then check
  the Release workflow and verify `SHA256SUMS` against the published assets.

## Project conventions and safety rules

- Keep changes small and focused. Do not add extra features, pages, services,
  or dependencies unless asked. Use libraries the project already uses.
- Edit existing files before creating new ones. Follow the style of the file
  you edit.
- Match the user's language. For this user, write in simple English: short
  sentences, active voice, common words, no unexplained jargon.
- Report only what you actually observed. If you did not run something, say so.
  A build or mocked test is not proof that the real app works.
- Never run commands that are hard to undo (push, reset, deploy, delete user
  data) unless the user asks. No `sudo`; if admin access is needed, use the
  elevation tool, not a shell command.
- Put temporary files in `/tmp` or `/var/tmp`, and clean them up when done. Do
  not touch the user's real home directory, running services, or system
  packages for tests (deploying to the local Lantern install is allowed when
  the user asks).
- When committing, use the existing git identity and include:
  `🤖 Generated with Freebuff` and
  `Co-Authored-By: Freebuff <noreply@freebuff.com>`.
- Never commit secrets, tokens, `.env` files, keystores, or local databases.
  They are in `.gitignore`; keep it that way.
- `gh` is authenticated as `konn-neko` (scopes include `repo` and `workflow`).
  Do not print credentials.

## Known traps and limits

- **MAC addresses on large scans:** a `/20` ping sweep (4094 hosts) exceeds the
  default kernel neighbour table (`gc_thresh3 = 1024`), so ARP entries for
  early responders can be evicted before the scan reads them. The scanner now
  re-reads ARP late and pings alive hosts without a MAC once more; keep that
  late refresh and the store merge (keep MAC/ID on missing MAC, migrate
  `ip:...` IDs) when touching scanning or `apply_scan_devices`.
- **Handlers and extractors:** `login` takes `PeerIp` (custom extractor)
  because `Option<ConnectInfo<SocketAddr>>` is not an axum extractor. Keep
  `into_make_service_with_connect_info::<SocketAddr>()` on every serve path
  (`lib.rs`, CLI, Android JNI) or the peer IP is missing and per-IP throttling
  is skipped (loopback is skipped by design).
- **Scheduler and speed tests:** scheduled speed tests share
  `state.speedtest_running` (`AtomicBool`); a manual speed test returns `409`
  while one runs. Schedule timing helpers live in `api.rs`
  (`next_run_for`, `normalize_daily_time`, `validate_utc_offset`) and
  `model.rs` (`parse_daily_time`, `next_daily_run_ms`).
- **Webhooks:** retries run inline in spawned tasks with delays 0/2/8 s and a
  6 s per-attempt timeout; test deliveries use the same retries. Delivery
  history is stored in `webhook_deliveries` and pruned with event retention.
  `speedtest.failed` is emitted as an event but is not in the selectable
  webhook event list in the UI. Send `secret: " "` to clear a saved secret;
  omit it (or send an empty string) to keep the existing one. To clear a scan
  target, PATCH with `target: null` or `target: ""`; omitting `target` keeps
  the current value.
- **Retention defaults are 0 (keep forever).** Never change defaults to delete
  existing user data. Event retention also removes old device uptime samples
  and webhook delivery history.
- **Export/import:** export is still `lantern-export-v1`, now with `schedules`
  and `webhooks` (including webhook secrets). Import is upsert-only and does
  not remove existing rows. The router body limit is 32 MB; raise it if imports
  grow.
- **Relay streaming:** `relay.rs` creates one `StreamGuard` before waiting for
  the response head and moves it into the response stream. Dropping it while
  the client is gone sends `HttpCancel` and removes the pending sender; normal
  completion disarms it. The relay waits 300 s for response headers. Each
  pending request uses a bounded channel (`HTTP_STREAM_BUFFER`, 32 events); the
  tunnel reader awaits space, so a slow client applies backpressure instead of
  growing memory. `relay_proxy` still strips hop headers and
  `authorization`/`cookie` and forwards only `FORWARD_RESPONSE_HEADERS`.
- **Linux release baseline:** older distributions (for example Debian 12 with
  glibc 2.36) warn or fail if a binary references GLIBC newer than 2.28.
- **Installers require admin for some steps:** non-root installs try to install
  OS packages and set raw-socket capabilities with elevation. When testing on a
  non-root host, avoid real package installs and capabilities; isolate with a
  temporary `HOME`/`XDG_*`, no GitHub credentials, and check the download/verify
  path separately. Do not leave services running on port 9000 or 9100.
- **Android is only tested on an x86_64 Android 15 emulator** (debug APK and a
  release APK signed with a temporary test key). Physical phones, ARM devices,
  older Android versions, real screen-off CPU sleep, and production signing
  are not verified. Release builds produce `lantern-android-release.apk` only
  when signing secrets/`android/keystore.properties` exist; otherwise the
  artifact is `lantern-android-debug.apk`.
- **Windows is not tested at runtime here.** Windows binaries are built by CI,
  and `install.ps1` is only parsed with PowerShell 7 (it must stay compatible
  with Windows PowerShell 5.1); no Windows runtime or Docker is available on
  the host. The Windows ARM64 asset name matches `install.ps1`
  (`lantern-windows-aarch64.exe`), but neither ARM Linux nor ARM Windows
  binaries are runtime-tested.
- **Docker publishing** uses the existing `Dockerfile`; the image is published
  to GHCR for `linux/amd64` and `linux/arm64` by the release workflow, which
  sets up QEMU for the arm64 build. Docker is not available on the dev host, so
  build the image in CI or on a Docker host.
- **macOS and iOS** are not supported yet.
- The relay is single-node, stores data in SQLite, and proxies traffic through
  the open WebSocket; it is not clustered.
- Android blocks ARP/route table access for normal apps, so Android devices
  have no MAC address and no default gateway shown; discovery uses ping/TCP,
  mDNS and SSDP.
- UI tests and browser checks in `README.md` were run earlier; do not repeat
  them for a small change unless the change needs it.

## Suggested next work (not started)

- Run the new release workflow on a real tag and verify the ARM assets, signed
  APK and GHCR image; test installed ARM binaries on real hardware.
- Test the signed Android release APK and the Docker image on real machines.
- Consider making `speedtest.failed` selectable for webhooks, and adding
  uptime history charts to other views.
- 2FA/TOTP for sign-in and relay-side per-user rate limits.
