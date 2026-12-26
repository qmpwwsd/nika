#!/usr/bin/env bash
# Smoke test of the 1.0 window on Linux (CI job `gui-smoke`), under Xvfb on a private session bus, in two parts.
# 1. The fakes app (the page of ui/dev over its own fake host, no code path to a host) writes a line when the page's
#    script has set the title.
# 2. The real app and the real `nika` beside it: the app starts the host, and the host ends by itself after the app.
# Exit 0 only when both hold. HOME and nika's and Claude's folders are throwaway ones. Not Claude's temp folder: the host
# also looks at the machine's /tmp/claude-<uid>.
# Needs: cargo, xvfb-run (xvfb, xauth), dbus-run-session (dbus-x11), timeout, and the Tauri build dependencies.
# NIKA_SMOKE_NO_SANDBOX=1 turns the WebKit sandbox off: only for a container without user namespaces, never in CI.
set -euo pipefail

if [[ "$(uname -s)" != Linux ]]; then
  echo "ui-smoke: Linux only (this is $(uname -s))." >&2
  exit 2
fi
for tool in cargo xvfb-run dbus-run-session timeout mktemp readlink; do
  command -v "$tool" >/dev/null || { echo "ui-smoke: missing tool: $tool" >&2; exit 2; }
done

cd "$(dirname "${BASH_SOURCE[0]}")/.."
REPO="$(pwd -P)"
APP_BIN="$REPO/target/debug/nika-app"
HOST_BIN="$REPO/target/debug/nika"

WORK="$(mktemp -d)"
RUN_PID=
HOST_PID=

# Ends the process this script started. `timeout` sends the signal to its whole group: Xvfb, bus, app.
stop_app() {
  if [[ -n $RUN_PID ]]; then
    kill -TERM "$RUN_PID" 2>/dev/null || true
    wait "$RUN_PID" 2>/dev/null || true
    RUN_PID=
  fi
}

# The pid the host of this run wrote into its own log, or nothing.
logged_host() {
  local log="$WORK/state/nika/logs/host.log"
  [[ -f $log ]] || return 0
  sed -n '/ started version=/{s/.* pid=\([0-9][0-9]*\).*/\1/p;q;}' "$log"
}

cleanup() {
  stop_app
  # A host that is left over is one this run started: it is named by the log in the throwaway folder, and it is
  # ended only when it is the program built here.
  [[ -n $HOST_PID ]] || HOST_PID="$(logged_host)"
  if [[ -n $HOST_PID && "$(readlink "/proc/$HOST_PID/exe" 2>/dev/null || true)" == "$HOST_BIN" ]]; then
    kill -TERM "$HOST_PID" 2>/dev/null || true
  fi
  rm -rf "$WORK"
}
trap cleanup EXIT

# Both builds come first: below, HOME is a throwaway folder and cargo would not find its toolchain. Both write the
# same file, so the fakes app is kept aside.
echo "== build the fakes app"
cargo build -p nika-app --features test-fakes --locked
[[ -x $APP_BIN ]] || { echo "ui-smoke: $APP_BIN was not built" >&2; exit 1; }
cp "$APP_BIN" "$WORK/nika-app-fakes"
echo "== build the app and nika"
cargo build -p nika-cli -p nika-app --locked
for built in "$APP_BIN" "$HOST_BIN"; do
  [[ -x $built ]] || { echo "ui-smoke: $built was not built" >&2; exit 1; }
done

# Throwaway HOME and dirs, so the app and the host do not see the real ones. The host still looks at the machine's
# Claude temp folder (/tmp/claude-<uid>): no variable moves it.
mkdir -m 700 "$WORK/home" "$WORK/nika-config" "$WORK/state" "$WORK/claude" "$WORK/run" "$WORK/config" \
  "$WORK/data" "$WORK/cache" "$WORK/tmp"
export HOME="$WORK/home" NIKA_CONFIG_DIR="$WORK/nika-config" XDG_STATE_HOME="$WORK/state" \
  CLAUDE_CONFIG_DIR="$WORK/claude" XDG_RUNTIME_DIR="$WORK/run" XDG_CONFIG_HOME="$WORK/config" \
  XDG_DATA_HOME="$WORK/data" NO_AT_BRIDGE=1 GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1
unset TMUX TMUX_PANE
if [[ ${NIKA_SMOKE_NO_SANDBOX:-} == 1 ]]; then export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1; fi

# Starts the app under Xvfb; both streams go to the second file: Ubuntu's xvfb-run runs the command with `2>&1`.
# The throwaway cache and temp folders are given here alone, so that cargo keeps its own.
start_app() {
  XDG_CACHE_HOME="$WORK/cache" TMPDIR="$WORK/tmp" \
    timeout -k 5 90 xvfb-run -a -s '-screen 0 1280x800x24' dbus-run-session -- "$1" >"$2" 2>&1 &
  RUN_PID=$!
}

fail() {
  echo "ui-smoke: FAIL $1 Last 40 lines of the app's output:" >&2
  tail -n 40 "$ERR" >&2 || true
  exit 1
}

echo "== 1/2 run the app under Xvfb (limit 60 s)"
ERR="$WORK/app.err"
WANTED='nika-fakes: title Dashboard · nika (fake data)'
start_app "$WORK/nika-app-fakes" "$ERR"

FOUND=no
for _ in $(seq 1 120); do
  if grep -qxF "$WANTED" "$ERR"; then FOUND=yes; break; fi
  kill -0 "$RUN_PID" 2>/dev/null || break
  sleep 0.5
done
stop_app
[[ $FOUND == yes ]] || fail "the page never set its title."

echo "== 2/2 the app starts the host (limit 60 s)"
ERR="$WORK/real.err"
start_app "$APP_BIN" "$ERR"
for _ in $(seq 1 120); do
  HOST_PID="$(logged_host)"
  [[ -z $HOST_PID ]] || break
  kill -0 "$RUN_PID" 2>/dev/null || break
  sleep 0.5
done
[[ -n $HOST_PID ]] || fail "no host started."
stop_app
APP_ENDED=$SECONDS
kill -0 "$HOST_PID" 2>/dev/null || fail "the host ended with the app."

echo "== 2/2 the host ends by itself (limit 90 s)"
for _ in $(seq 1 180); do
  kill -0 "$HOST_PID" 2>/dev/null || break
  sleep 0.5
done
if kill -0 "$HOST_PID" 2>/dev/null; then fail "the host still runs 90 s after the app."; fi
# The idle exit is 60 s, so a host that is gone much earlier did not end by itself: it crashed.
(( SECONDS - APP_ENDED >= 45 )) || fail "the host was gone less than 45 s after the app."
HOST_PID=
echo "ui-smoke: PASS"
