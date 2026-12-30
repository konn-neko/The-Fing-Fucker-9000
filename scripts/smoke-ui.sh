#!/usr/bin/env bash
# Smoke-test the built agent binary end to end.
#
# Starts `lantern serve` on a random loopback port with a temporary data
# directory and no login, then checks:
#   - /api/health, /api/bootstrap and the main read-only API routes
#   - the embedded web UI is served at /
#   - a headless browser renders the app into #root (when Chrome/Chromium is
#     available; set REQUIRE_BROWSER=1 to fail instead of skipping)
#
# Usage: scripts/smoke-ui.sh [path-to-lantern-binary] [--no-browser]
# Default binary: target/release/lantern, then target/debug/lantern.
set -euo pipefail

REQUIRE_BROWSER="${REQUIRE_BROWSER:-0}"
BROWSER_CHECK=1
BIN=""
for arg in "$@"; do
    case "$arg" in
        --no-browser) BROWSER_CHECK=0 ;;
        *) BIN="$arg" ;;
    esac
done
if [ -z "$BIN" ]; then
    for candidate in target/release/lantern target/debug/lantern; do
        if [ -x "$candidate" ]; then
            BIN="$candidate"
            break
        fi
    done
fi
[ -n "$BIN" ] && [ -x "$BIN" ] || { echo "Error: lantern binary not found (pass its path)." >&2; exit 1; }

fetch() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsS --max-time 10 "$1"
    else
        wget -q -T 10 -O - "$1"
    fi
}

TMP="$(mktemp -d)"
PORT="$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
)"
BASE="http://127.0.0.1:$PORT"
"$BIN" --data-dir "$TMP/data" serve --bind 127.0.0.1 --port "$PORT" --no-auth >"$TMP/server.log" 2>&1 &
SERVER_PID=$!
cleanup() {
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
    rm -rf "$TMP"
}
trap cleanup EXIT

ready=0
for _ in $(seq 1 60); do
    if fetch "$BASE/api/health" >"$TMP/health.json" 2>/dev/null; then
        ready=1
        break
    fi
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
        echo "Error: lantern exited before becoming ready. Log:" >&2
        cat "$TMP/server.log" >&2
        exit 1
    fi
    sleep 0.5
done
if [ "$ready" != 1 ]; then
    echo "Error: lantern did not answer /api/health within 30 seconds. Log:" >&2
    cat "$TMP/server.log" >&2
    exit 1
fi

python3 - "$TMP/health.json" <<'PY'
import json, sys
data = json.load(open(sys.argv[1]))
assert data.get("status") == "ok", data
print("health ok:", data.get("version", "?"))
PY

for route in /api/system/bootstrap /api/settings/general /api/devices /api/schedules /api/webhooks /api/events; do
    out="$TMP/$(echo "$route" | tr '/' '_').json"
    fetch "$BASE$route" >"$out"
    python3 - "$out" "$route" <<'PY'
import json, sys
path, route = sys.argv[1], sys.argv[2]
with open(path) as fh:
    data = json.load(fh)
if route == "/api/system/bootstrap":
    assert "auth_enabled" in data and "features" in data, sorted(data)[:10]
print("api ok:", route)
PY
done

fetch "$BASE/" >"$TMP/index.html"
grep -q '<div id="root">' "$TMP/index.html" || { echo "Error: index.html has no #root element" >&2; exit 1; }
if grep -qi 'src="/assets/' "$TMP/index.html"; then
    asset="$(grep -oE 'src="/assets/[^"]+"' "$TMP/index.html" | head -n 1 | cut -d'"' -f2)"
    fetch "$BASE$asset" >"$TMP/asset.js"
    [ -s "$TMP/asset.js" ] || { echo "Error: UI asset $asset failed to load" >&2; exit 1; }
fi
echo "ui html ok"

if [ "$BROWSER_CHECK" != 1 ]; then
    echo "Browser check skipped (--no-browser)."
    exit 0
fi

CHROME=""
for candidate in google-chrome google-chrome-stable chromium chromium-browser chrome; do
    if command -v "$candidate" >/dev/null 2>&1; then
        CHROME="$candidate"
        break
    fi
done
if [ -z "$CHROME" ]; then
    if [ "$REQUIRE_BROWSER" = "1" ]; then
        echo "Error: no Chrome/Chromium found for the browser smoke check." >&2
        exit 1
    fi
    echo "Browser check skipped (no Chrome/Chromium found)."
    exit 0
fi

CHROME_FLAGS=(--headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --hide-scrollbars --window-size=1280,900 --virtual-time-budget=8000 --dump-dom)
if command -v timeout >/dev/null 2>&1; then
    timeout 45 "$CHROME" "${CHROME_FLAGS[@]}" "$BASE/" >"$TMP/dom.html" 2>"$TMP/chrome.log" || true
else
    "$CHROME" "${CHROME_FLAGS[@]}" "$BASE/" >"$TMP/dom.html" 2>"$TMP/chrome.log" || true
fi
if ! grep -Eq 'id="root"><[a-zA-Z]' "$TMP/dom.html" || ! grep -q 'Lantern' "$TMP/dom.html"; then
    echo "Error: headless browser did not render the Lantern UI." >&2
    head -c 400 "$TMP/chrome.log" >&2 || true
    echo >&2
    exit 1
fi
if grep -q 'id="root"></div>' "$TMP/dom.html"; then
    echo "Error: #root is still empty after rendering." >&2
    exit 1
fi
echo "browser render ok ($CHROME)"
