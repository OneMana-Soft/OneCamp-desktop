#!/usr/bin/env bash
# Calls in the Linux app, end to end. CI runs this (.github/workflows/ci.yml).
#
# Starts the desktop app under Xvfb, built with WebKitGTK's fake camera and
# microphone (the mock-capture feature) and with a local stand-in saved as its
# workspace, and checks that:
#   - the workspace's page has getUserMedia;
#   - getUserMedia({audio: true, video: true}) resolves there, with an audio
#     and a video track;
#   - in the same window, a page from another origin is refused
#     (NotAllowedError).
# It also prints, without failing on them: whether RTCPeerConnection exists
# and, if it does, a WebRTC call between two peer connections in the page; the
# device names before and after the grant; what MediaRecorder records (as a
# clip would); and what screen sharing does.
#
# RTCPeerConnection is reported, not required: WebKitGTK builds WebRTC only as
# an experimental feature, and Debian, Ubuntu (CI's system), Fedora and Arch
# build it without, so there it is missing whatever the app switches on.
#
# What it cannot show: real devices, the real screen picker (that needs a
# desktop session with PipeWire and the XDG desktop portal), and a call through
# a LiveKit server.
#
# Usage: tests/linux-calls/run.sh [APP]
#   APP  an app built with --features mock-capture. Without one, the script
#        builds it (cargo build --features mock-capture).
#   OUT  (environment) where the reports, the app's log and the screenshots
#        go; a new temporary directory by default.
# Needs xvfb-run, dbus-run-session and python3. Uses xdotool (the screen-share
# click) and ImageMagick's import (screenshots) when they are installed.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

# Second half: runs under Xvfb and a session bus, started by the first half.
if [[ ${1:-} == --inside ]]; then
  # Xvfb has no GPU: in compositing mode WebKit stops repainting after the
  # first frame, so the screenshots would show a stale page. It changes how
  # the page is drawn, nothing this test checks.
  export WEBKIT_DISABLE_COMPOSITING_MODE=1
  "$APP" >"$OUT/app.log" 2>&1 &
  app=$!
  seen() { grep -q "\"step\": \"$1\"" "$REPORTS" 2>/dev/null; }
  shot() { if command -v import >/dev/null; then import -window root "$OUT/$1.png" || true; fi; }
  clicked='' shot_taken='' extras=0
  for _ in $(seq 1 600); do # 120 s
    if ! kill -0 "$app" 2>/dev/null; then
      echo "The app exited before the test finished." >&2
      break
    fi
    if seen done || seen crash; then
      break
    fi
    # The extras after the checks get 30 s at most.
    if seen core-done; then
      extras=$((extras + 1))
      if ((extras > 150)); then
        echo "The extras did not finish within 30 s; stopping there." >&2
        break
      fi
    fi
    if [[ -z $shot_taken ]] && seen record; then
      shot_taken=1
      shot workspace
    fi
    if [[ -z $clicked ]] && seen screen-ready; then
      clicked=1
      if command -v xdotool >/dev/null; then
        window=$(timeout 10 xdotool search --sync --onlyvisible --name '^OneCamp$' | head -n 1 || true)
        if [[ -n $window ]]; then
          xdotool mousemove --window "$window" 400 400 click 1 || true
        fi
      fi
    fi
    sleep 0.2
  done
  shot last
  kill "$app" 2>/dev/null || true
  wait "$app" 2>/dev/null || true
  exit 0
fi

APP=${1:-}
if [[ -z $APP ]]; then
  repo=$(cd "$here/../.." && pwd)
  cargo build --manifest-path "$repo/src-tauri/Cargo.toml" --features mock-capture
  APP=${CARGO_TARGET_DIR:-$repo/src-tauri/target}/debug/onecamp-desktop
fi
APP=$(realpath "$APP")
OUT=${OUT:-$(mktemp -d)}
mkdir -p "$OUT"
REPORTS=$OUT/reports.jsonl
: >"$REPORTS"
PORT=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
export APP OUT REPORTS

# A fresh profile, with the stand-in saved as the workspace, as if someone had
# typed http://localhost:PORT on the setup page.
profile=$(mktemp -d)
python3 "$here/server.py" "$PORT" "$REPORTS" &
server=$!
trap 'kill "$server" 2>/dev/null || true; rm -rf "$profile"' EXIT
export HOME=$profile/home XDG_DATA_HOME=$profile/data XDG_CONFIG_HOME=$profile/config \
  XDG_CACHE_HOME=$profile/cache XDG_RUNTIME_DIR=$profile/run
mkdir -p "$HOME" "$XDG_DATA_HOME/dev.onemana.onecamp" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME"
mkdir -m 700 "$XDG_RUNTIME_DIR"
printf '{"workspace_url": "http://localhost:%s/"}\n' "$PORT" >"$XDG_DATA_HOME/dev.onemana.onecamp/settings.json"

echo "App: $APP"
echo "Workspace: http://localhost:$PORT/   Other origin: http://127.0.0.1:$PORT/   Output: $OUT"
timeout 180 xvfb-run -a -s "-screen 0 1280x900x24" dbus-run-session -- bash "$here/run.sh" --inside || true

if ! python3 - "$REPORTS" <<'EOF'; then
import json
import sys

reports = [json.loads(line) for line in open(sys.argv[1], encoding="utf-8") if line.strip()]


def step(role, name):
    return next((r for r in reports if r.get("role") == role and r.get("step") == name), None)


failures = []


def check(ok, what):
    print(("PASS  " if ok else "FAIL  ") + what)
    if not ok:
        failures.append(what)


features = step("workspace", "features")
check(features is not None, "the app opened the workspace's page")
if features:
    print("      " + str(features.get("userAgent")))
    check(features.get("getUserMedia") == "function", "getUserMedia exists (%s)" % features.get("getUserMedia"))

media = step("workspace", "getUserMedia") or {}
kinds = sorted(t["kind"] for t in media.get("tracks") or [])
check(
    bool(media.get("ok")) and kinds == ["audio", "video"],
    "the workspace gets a camera and a microphone (%s)" % str(kinds if media.get("ok") else (media.get("error"), media.get("message"))),
)

other = step("other", "getUserMedia") or {}
check(
    "ok" in other and not other["ok"] and other.get("error") == "NotAllowedError",
    "another origin is refused (%s)" % str((other.get("error"), other.get("message")) if other else "it never reported"),
)

# Reported, not required.
if features:
    shown = {k: features.get(k) for k in ("RTCPeerConnection", "getDisplayMedia", "MediaRecorder", "secureContext")}
    print("INFO  features: %s" % json.dumps(shown))
for name in ("devices-before", "devices-after", "record", "webrtc", "screen"):
    r = step("workspace", name)
    shown = {k: v for k, v in (r or {}).items() if k not in ("role", "origin", "step", "host")}
    print("INFO  %s: %s" % (name, json.dumps(shown) if r else "not reported"))
for r in reports:
    if r.get("step") == "crash":
        print("INFO  the page failed: %s" % r.get("error"))

sys.exit(1 if failures else 0)
EOF
  echo "--- the app's log (last 60 lines)"
  tail -n 60 "$OUT/app.log" || true
  exit 1
fi
