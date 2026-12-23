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
   `{"username":"admin","password":"..."}` sets an `HttpOnly`, `SameSite=Lax`
   cookie. Call `POST /api/auth/logout` to end it.
2. **Bearer API token**: create tokens under Settings → Security or with
   `POST /api/auth/tokens`. Send `Authorization: Bearer lt_...`. The full token
   is shown only once; only its hash is stored.
3. **First-run setup**: when no users exist, `POST /api/auth/setup` creates the
   admin account. If `LANTERN_ADMIN_PASSWORD` is set in the environment on
   first start, the server seeds that account automatically.

Use `--no-auth` / `LANTERN_DISABLE_AUTH=true` only on loopback or a trusted
network.

After 10 failed sign-in attempts for the same username within 5 minutes,
`POST /api/auth/login` returns `429` until the window passes.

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
| `GET` | `/api/auth/tokens` | List API tokens (metadata only) |
| `POST` | `/api/auth/tokens` | Create token `{name}`; response includes the `lt_...` token once |
| `DELETE` | `/api/auth/tokens/{id}` | Revoke a token |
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
| `GET` | `/api/schedules` | Scheduled scans |
| `POST` | `/api/schedules` | Create schedule `{name, profile_id, target, interval_minutes, enabled}` |
| `PATCH` | `/api/schedules/{id}` | Partial update (for example `{enabled:false}`) |
| `DELETE` | `/api/schedules/{id}` | Delete schedule |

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

### Events, webhooks and export

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/api/events` | Activity feed. Query: `limit`, `unread=1`, `device_id` |
| `POST` | `/api/events/{id}/read` | Mark one event read |
| `POST` | `/api/events/read-all` | Mark all read |
| `DELETE` | `/api/events` | Clear events |
| `GET` | `/api/webhooks` | List webhooks and last delivery status |
| `POST` | `/api/webhooks` | Create `{name, url, secret?, events, enabled}` |
| `PUT` | `/api/webhooks/{id}` | Update. Omit `secret` to keep it, send `" "` to clear it |
| `DELETE` | `/api/webhooks/{id}` | Delete webhook |
| `POST` | `/api/webhooks/{id}/test` | Send a test delivery |
| `GET` | `/api/export` | Full JSON backup (settings, devices, profiles, scans, events, webhooks) |

Webhook deliveries are `POST` requests with a JSON body:

```json
{
  "event": { "id": "...", "kind": "device.new", "severity": "info", "message": "...", "created_at": 1790000000000 },
  "agent": { "name": "My Network", "hostname": "home-server", "version": "0.1.0" },
  "sent_at": 1790000000000
}
```

Headers: `X-Lantern-Event` (event kind), `X-Lantern-Delivery` (event id) and,
when a signing secret is set, `X-Lantern-Signature: sha256=<hex HMAC-SHA256 of
the raw body>`.

### Settings

| Method | Path | Notes |
| --- | --- | --- |
| `PATCH` | `/api/settings/features` | Partial feature flags object, e.g. `{"speedtest": false}` |
| `GET` | `/api/settings/general` | Network name and default scan profile |
| `PATCH` | `/api/settings/general` | `{network_name?, default_profile?}` |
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
| `ANY` | `/api/relay/agents/{id}/proxy/{*path}` | Proxied request to the agent's API/UI path (for example `.../proxy/api/dashboard`) through the tunnel |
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
