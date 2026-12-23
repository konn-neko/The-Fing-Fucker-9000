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
| `scripts/build-linux-release.sh` | Release Linux build with the glibc 2.28 baseline |
| `scripts/build-android.sh` | Android APK build helper |
| `.github/workflows/` | CI and release pipelines |

The web UI must be built before compiling the Rust binary from source. Without
`web/dist`, the binary shows an explanatory message instead of the UI.

## Current release state (2026-12-23)

- First release published: `v0.1.0`
  (<https://github.com/konn-neko/The-Fing-Fucker-9000/releases/tag/v0.1.0>),
  tag points at `86f57f0`.
- Release assets:
  - `lantern-linux-x86_64` (glibc 2.28 baseline)
  - `lantern-windows-x86_64.exe`
  - `lantern-android-debug.apk`
  - `SHA256SUMS` (hashes of the three assets above)
- `install.sh` and `install.ps1` download `SHA256SUMS` from the same release
  and refuse to install when the file is missing, empty, has no entry, or the
  hash does not match. `--checksum` / `-Checksum` overrides the manifest.
  Local `--binary` / `-BinaryPath` and `--from-source` / `-FromSource` skip the
  checksum check.
- The release workflow builds all artifacts first, then one `publish-release`
  job creates `SHA256SUMS` and publishes all four assets together.
- A clean unauthenticated shell ran the README install command successfully:
  it downloaded latest (`v0.1.0`), verified `SHA256SUMS`, and installed
  `lantern 0.1.0`.
- `main` is the default branch. The Freebuff worktree branch
  `freebuff/cross-platform-rust-network-scanner-agent` is kept at the same
  commit as `main`; push to that branch and fast-forward `main` when needed.

## Checks to run

Run the smallest check that covers your change:

```bash
# Rust tests (core scanner/STUN/tools/store, server API/auth/relay, Android JNI harness)
cargo test --locked -p lantern-core -p lantern-server -p lantern-android

# Frontend typecheck and production build
cd web && npm run build

# Installer syntax
bash -n install.sh
bash -n scripts/build-android.sh
bash -n scripts/build-linux-release.sh
```

- `install.ps1` is syntax-checked in CI with PowerShell's parser; there is no
  Windows runtime on the development host, so it is not executed there.
- Linux release binary: run `bash scripts/build-linux-release.sh`. It downloads
  checksum-verified Zig 0.17.1 and cargo-zigbuild 0.25.1 when missing, builds
  with `cargo zigbuild --target x86_64-unknown-linux-gnu.2.28`, and fails if
  the binary references a GLIBC symbol newer than 2.28. Do not replace this
  with a plain `cargo build --release` for release assets.
- CI (`.github/workflows/ci.yml`) runs on pushes to `main` and pull requests:
  Rust tests, Linux (glibc 2.28) and Windows builds, installer checks, and an
  Android debug APK. The release workflow runs on tags matching `v*` (or by
  manual dispatch with a tag).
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
- Put temporary files in `/tmp`, and clean them up when done. Do not touch the
  user's real home directory, running services, or system packages for tests.
- When committing, use the existing git identity and include:
  `🤖 Generated with Freebuff` and
  `Co-Authored-By: Freebuff <noreply@freebuff.com>`.
- Never commit secrets, tokens, `.env` files, keystores, or local databases.
  They are in `.gitignore`; keep it that way.
- `gh` is authenticated as `konn-neko` (scopes include `repo` and `workflow`).
  Do not print credentials.

## Known traps and limits

- **Docs drift:** `docs/API.md` says the session cookie is `SameSite=Lax`, but
  `crates/lantern-server/src/auth.rs` sets `SameSite=Strict`. It also says
  `/api/export` includes webhooks, but `export_data` in
  `crates/lantern-server/src/api.rs` exports devices, profiles, scans, events,
  speedtests and settings only (no schedules, webhooks, or import). Fix the
  code or the docs if you touch that area.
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
  are not verified. The release asset is `lantern-android-debug.apk`.
- **Windows is not tested at runtime here.** The Windows binary is built by CI,
  and `install.ps1` is only parsed with PowerShell 7 (it must stay compatible
  with Windows PowerShell 5.1); no Windows runtime or Docker is available on
  the host.
- **ARM Linux/Windows** have no prebuilt binaries yet; the installers switch to
  a source build on those architectures (Termux always builds from source).
- **macOS and iOS** are not supported yet.
- The relay is single-node, stores data in SQLite, and proxies traffic through
  the open WebSocket; it is not clustered.
- Android blocks ARP/route table access for normal apps, so Android devices
  have no MAC address and no default gateway shown; discovery uses ping/TCP,
  mDNS and SSDP.
- UI tests and browser checks in `README.md` were run earlier; do not repeat
  them for a small change unless the change needs it.

## Suggested next work (not started)

Ranked earlier, in rough order: sign-in hardening (per-IP limits, 2FA/token
scopes), automated integration/UI tests plus clippy/fmt in CI, complete
backup/restore (schedules and webhooks in export, add import), scan/speedtest
retention, reliable webhooks (retries/presets) and scheduled speed tests,
signed release Android APK, ARM64 Linux/Windows binaries and published Docker
images, streaming tunnel responses, and fixing the `docs/API.md` drift above.
