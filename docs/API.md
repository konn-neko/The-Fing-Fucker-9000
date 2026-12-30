# Lantern HTTP API

Every agent and the relay expose a JSON API plus a WebSocket, and serve the web
UI on the same origin. This document lists the routes so scripts, widgets and
integrations can use them directly.

- Base URL (self-hosted agent): `http://127.0.0.1:9000`
- Base URL (relay portal): `http://127.0.0.1:9100`
- Remote agent through a relay: `https://relay.example.com/api/relay/agents/{agent_id}/proxy/{path}`
  (for example `/api/relay/agents/{id}/proxy/api/dashboard`)
- Requests and responses use JSON and `snake_case` field names.
- Errors: non-2xx with `{"error": "message"}`. A disabled feature flag returns
  `403` with a message naming the flag.

## Authentication

Enabled by default. Three ways to authenticate:

1. **Session cookie** (web UI): `POST /api/auth/login` with
   `{"username":"admin","password":"..."}` sets an `HttpOnly`,
   `SameSite=Strict` cookie (plus `Secure` on HTTPS or forwarded HTTPS
   requests). Call `POST /api/auth/logout` to end it. Sessions expire after
   30 days and can be listed and revoked in Settings → Security.
2. **Bearer API token**: create tokens under Settings → Security or with
   `POST /api/auth/tokens`. Send `Authorization: Bearer lt_...`. The full token
   is shown only once; only its hash is stored. Tokens have a `scope`:
   `full` (default) or `read` (only safe `GET` requests; other requests return
   `403`). An optional `expires_in_days` (1–3650) sets an expiry; expired
   tokens are rejected.
3. **First-run setup**: when no users exist, `POST /api/auth/setup` creates the
   admin account. If `LANTERN_ADMIN_PASSWORD` is set in the environment on
   first start, the server seeds that account automatically.

Use `--no-auth` / `LANTERN_DISABLE_AUTH=true` only on loopback or a trusted
network.

After 10 failed sign-in attempts for the same username within 5 minutes, or
30 failed attempts from the same client IP within 5 minutes,
`POST /api/auth/login` returns `429` until the window passes. Loopback peers
(the local UI and relay tunnel traffic) are not limited by IP. A trusted
proxy (`--trust-proxy` / `LANTERN_TRUST_PROXY`) uses the first
`X-Forwarded-For` address for this limit.

### Auth routes

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/api/health` | Public. `{status, mode, version, time}` |
| `GET` | `/api/system/bootstrap` | Public. UI bootstrap: mode, auth state, setup needed, user, features |
| `POST` | `/api/auth/setup` | First-run admin creation `{username, password}` |
| `POST` | `/api/auth/login` | `{username, password}` |
| `POST` | `/api/auth/logout` | Ends the session |
| `GET` | `/api/auth/me` | Current user |
| `POST` | `/api/auth/password` | Change password `{current_password, new_password}` |
| `GET` | `/api/auth/tokens` | List tokens with `scope` and `expires_at` (no secrets) |
| `POST` | `/api/auth/tokens` | Create token `{name, scope?, expires_in_days?}`; response includes the `lt_...` token once. `scope` is `full` or `read`; `expires_in_days` is 1–3650 |
| `DELETE` | `/api/auth/tokens/{id}` | Revoke a token |
| `GET` | `/api/auth/sessions` | List active browser sessions (public `id`, `created_at`, `expires_at`, `current`) |
| `DELETE` | `/api/auth/sessions/{id}` | Revoke another session; the current session must use logout |
| `GET` | `/api/system/meta` | Version, OS, host, data dir, uptime, features, relay status |

Example with a token:

```bash
curl -H "Authorization: Bearer $LANTERN_TOKEN" \
  http://127.0.0.1:9000/api/dashboard
```

## Agent routes

All agent routes require authentication. Many check a feature flag; the flag
name is shown in the error message when disabled.

### Dashboard and devices

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/api/dashboard` | Summary: counts, recent events, scan state, network/STUN facts, speed test trend |
| `GET` | `/api/devices` | All known devices |
| `GET` | `/api/devices/{id}` | One device with ports, services and metadata |
| `PATCH` | `/api/devices/{id}` | Update `name`, `type_override` (plus `clear_type_override: true`), `custom_icon`, `custom_color`, `tags`, `notes`, `favorite`, `ignored`, `trusted` |
| `DELETE` | `/api/devices/{id}` | Forget a device |
| `POST` | `/api/devices/{id}/wake` | Send a Wake-on-LAN magic packet (needs a known MAC) |
| `GET` | `/api/devices/{id}/events` | Event history for the device |
| `GET` | `/api/devices/{id}/uptime` | Online history. Query: `days` (1–90, default 7). Returns `uptime_percent` (`null` without history), `since`, `now`, `online` and `samples` (`[{ts, online}]`, last 100 state changes) |

A device keeps its MAC address and ID when a later scan cannot read its MAC
(identity is merged by IP). When an online device opens new ports, the change
is stored and a `device.ports` event is created. Online/offline changes are
recorded for uptime history. Old IP-only duplicate rows for the same address
are merged into the device with the MAC address.

### Scans, profiles and schedules

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/api/scans` | Scan history |
| `POST` | `/api/scans` | Start a scan: `{profile_id}` or `{profile: {...}}`, optional `targets: ["192.168.1.0/24"]` |
| `GET` | `/api/scans/{id}` | Scan record and progress |
| `DELETE` | `/api/scans/{id}` | Remove from history |
| `POST` | `/api/scans/{id}/cancel` | Cancel a running scan |
| `GET` | `/api/profiles` | Built-in and custom scan profiles |
| `POST` | `/api/profiles` | Create a custom profile |
| `PUT` | `/api/profiles/{id}` | Update a custom profile |
| `DELETE` | `/api/profiles/{id}` | Delete a custom profile |
| `GET` | `/api/schedules` | Scheduled scans and speed tests |
| `POST` | `/api/schedules` | Create a schedule (see fields below) |
| `PATCH` | `/api/schedules/{id}` | Partial update (for example `{enabled:false}`); send `daily_time: ""` to clear daily mode, `target: null` (or `""`) to clear a scan target and `clear_utc_offset: true` to use agent local time |
| `DELETE` | `/api/schedules/{id}` | Delete schedule |

Schedule fields:

- `kind`: `scan` (default) or `speedtest`. A `speedtest` schedule runs the
  built-in speed test and emits the `speedtest.completed` event (or
  `speedtest.failed` when it fails). `profile_id` is required for `scan`
  schedules and ignored for `speedtest`.
- `interval_minutes`: repeat interval, 1–43200. Required for interval
  schedules; defaults to 1440 when `daily_time` is set.
- `daily_time`: optional `HH:MM` (24-hour clock) to run at a fixed time each
  day. `PATCH` with `""` returns to interval mode.
- `utc_offset_minutes`: optional fixed UTC offset, −720 to 840, used with
  `daily_time`. Omit or send `clear_utc_offset: true` to follow the agent’s
  local time zone.
- `name`, `target`, `enabled` as before. `next_run_at` is recalculated when
  timing changes or a paused schedule is resumed.

Built-in profiles: `quick`, `balanced`, `deep`, `passive`, `quiet`. A scan
profile controls discovery methods (`arp`, `mdns`, `ssdp`, `netbios`,
`ping_sweep`), port scanning (`ports`: `none`, `top:32`, `1-1024`, `22,80,443`),
timeouts, concurrency, banner grabbing and HTTP fingerprinting.

Start a quick scan of one host:

```bash
curl -X POST http://127.0.0.1:9000/api/scans \
  -H "Authorization: Bearer $LANTERN_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"profile_id":"quick","targets":["192.168.1.10"]}'
```

### Network and diagnostics

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/api/network` | Cached interfaces, gateway, DNS, public IP, Wi-Fi, STUN report |
| `POST` | `/api/network` | Refresh network info and STUN |
| `POST` | `/api/network/stun` | Run STUN against `{server?}` or the built-in three servers |
| `POST` | `/api/network/nat-map` | Create a router port mapping `{port, protocol, method, lifetime_secs}` via UPnP IGD / NAT-PMP |
| `POST` | `/api/tools/ping` | `{host, count}` |
| `POST` | `/api/tools/traceroute` | `{host, max_hops}` |
| `POST` | `/api/tools/dns` | `{name, record_type}` where type is `A`, `AAAA`, `MX`, `TXT`, `NS`, `CNAME` or `ALL` |
| `POST` | `/api/tools/portscan` | `{host, ports?, timeout_ms?}` |
| `POST` | `/api/tools/whois` | `{query}` (domain or IP) |
| `POST` | `/api/tools/wol` | `{mac, broadcast?}` |
| `POST` | `/api/tools/speedtest` | Optional `{duration_secs}`; measures download, upload, ping, jitter |
| `GET` | `/api/speedtests` | Speed test history |

Tool calls are synchronous and return when finished. Each tool has its own
feature flag (`tool_ping`, `tool_traceroute`, `tool_dns`, `tool_whois`,
`tool_portscan`, `tool_wol`, `speedtest`, `stun`, `nat_mapping`).

### Events, webhooks, backup and retention

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/api/events` | Activity feed. Query: `limit`, `unread=1`, `device_id` |
| `POST` | `/api/events/{id}/read` | Mark one event read |
| `POST` | `/api/events/read-all` | Mark all read |
| `DELETE` | `/api/events` | Clear events |
| `GET` | `/api/webhooks` | List webhooks with `format` and last delivery status |
| `POST` | `/api/webhooks` | Create `{name, url, secret?, format?, events, enabled}` |
| `PUT` | `/api/webhooks/{id}` | Update. Omit `secret` to keep it, send `" "` to clear it |
| `DELETE` | `/api/webhooks/{id}` | Delete webhook and its delivery history |
| `POST` | `/api/webhooks/{id}/test` | Send a test delivery (with retries) |
| `GET` | `/api/webhooks/{id}/deliveries` | Recent delivery attempts (newest first, up to 25): `{id, event_kind, event_id, ok, status, attempts, duration_ms, created_at}` |
| `GET` | `/api/export` | Full JSON backup (`lantern-export-v1`): settings, devices, profiles, scans, events, speed tests, schedules and webhooks |
| `POST` | `/api/import` | Import a backup JSON file (same format) |

Webhook events: `device.new`, `device.offline`, `device.back_online`,
`device.ports` (a known device opened new ports), `scan.completed`,
`scan.failed`, `speedtest.completed` and `system`. An empty `events` list
subscribes to all events.

`format` selects the payload shape: `json` (default), `slack`, `discord` or
`ntfy`.

- `json`: the full envelope below. When a signing secret is set, the request
  carries `X-Lantern-Signature: sha256=<hex HMAC-SHA256 of the raw body>`.
- `slack`: `{"text": "<event title>: <message>"}`.
- `discord`: `{"content": "<event title>: <message>"}`.
- `ntfy`: plain-text body `<event title>: <message>` with a `Title` header.

JSON envelope:

```json
{
  "event": { "id": "...", "kind": "device.new", "severity": "info", "message": "...", "created_at": 1790000000000 },
  "agent": { "name": "My Network", "hostname": "home-server", "version": "0.1.0" },
  "sent_at": 1790000000000
}
```

All formats send the `X-Lantern-Event` (event kind) and `X-Lantern-Delivery`
(event id) headers. Each delivery is tried up to 3 times: immediately, after
2 seconds and after 8 seconds. Each attempt has a 6-second timeout. Every
delivery (success or failure) is stored in the delivery history. Test
deliveries also use the retry sequence.

Backup and restore:

- `GET /api/export` returns `{"format": "lantern-export-v1", "exported_at": ..., ...}`
  with `devices`, `profiles`, `scans`, `events`, `speedtests`, `schedules`,
  `webhooks` and `settings`. API tokens, passwords and the relay enrollment
  token are never included. Webhook signing secrets are included, so keep
  backup files private.
- `POST /api/import` takes the same object and adds or updates items by ID.
  It does not delete existing items that are absent from the file. Settings
  from the file are applied. The response is
  `{"ok": true, "imported": {devices, profiles, scans, events, speedtests, schedules, webhooks}, "skipped": {...}}`.
- The JSON request body limit is 32 MB.

Data retention is configured in General settings: `scan_retention_days`,
`event_retention_days` and `speedtest_retention_days`. `0` keeps records
forever; values up to 3650 remove older scans, events (with device uptime
samples and webhook delivery history) and speed tests. Pruning runs hourly
and right after settings are saved.

### Settings

| Method | Path | Notes |
| --- | --- | --- |
| `PATCH` | `/api/settings/features` | Partial feature flags object, e.g. `{"speedtest": false}` |
| `GET` | `/api/settings/general` | Network name, default scan profile and retention days |
| `PATCH` | `/api/settings/general` | `{network_name?, default_profile?, scan_retention_days?, event_retention_days?, speedtest_retention_days?}` (retention: 0–3650 days, 0 = keep forever) |
| `GET` | `/api/settings/relay` | Relay URL, token, name and live status |
| `PUT` | `/api/settings/relay` | `{enabled, relay_url, token?, agent_name?}`. Blank token keeps the stored one |

Agent-only route: `GET /metrics` returns Prometheus text when the `prometheus`
feature flag is on. When login is enabled, scrape it with an API token
(`Authorization: Bearer lt_...`).

## Relay routes

The relay runs the same auth, settings and bootstrap routes as an agent, plus:

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/api/relay/agents` | Fleet list with online state and agent metadata |
| `POST` | `/api/relay/agents` | Enroll an agent `{name}`. Returns `{agent, token, enroll_command}`; token shown once |
| `PATCH` | `/api/relay/agents/{id}` | Rename `{name}` |
| `DELETE` | `/api/relay/agents/{id}` | Remove the agent and invalidate its token |
| `ANY` | `/api/relay/agents/{id}/proxy/{*path}` | Proxied request to the agent's API/UI path (for example `.../proxy/api/dashboard`) through the tunnel. Response bodies are streamed as they arrive through a bounded per-request buffer (a slow client applies backpressure instead of growing relay memory); the relay waits up to 300 seconds for response headers and cancels the agent request when the client disconnects |
| `GET` | `/api/relay/agents/{id}/tunnel-ws` | WebSocket bridge to the agent's `/api/ws` |

Agent tunnel endpoint (public, authenticated by the enrollment token):
`GET /relay/v1/agent` as a WebSocket with `Authorization: Bearer lr_...`.
Enrollment tokens are `lr_` + 64 hex chars and are stored hashed (SHA-256).

## WebSocket live events

Connect to `/api/ws` on the agent (cookie or bearer token) or to
`/api/relay/agents/{id}/tunnel-ws` on the relay (relay session). Send `"ping"`
to keep the connection alive; the server answers `{"kind":"pong",...}`.
Server frames look like:

```json
{ "kind": "hello", "data": { "mode": "agent", "version": "0.1.0" }, "at": 1790000000000 }
{ "kind": "event.created", "data": { "id": "...", "kind": "device.new", "severity": "info" }, "at": 1790000000000 }
{ "kind": "scan.updated", "data": { "id": "...", "status": "running", "progress": { "percent": 42 } }, "at": 1790000000000 }
```

The web UI re-fetches the current page (debounced) when a frame arrives.

## Feature flags

Changing a flag through `PATCH /api/settings/features` takes effect
immediately: the API rejects disabled features with `403` and the UI hides
their pages, tools and controls. There are 23 flags in four groups
(discovery and scanning, diagnostics and speed, automation and integrations,
interface and views); see Settings → Feature flags in the UI for the complete
list with descriptions.
