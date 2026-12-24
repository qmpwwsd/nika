#!/usr/bin/env bash
# Smoke test of the 1.0 window on Linux (CI job `gui-smoke`).
# Builds the fakes app (the page of ui/dev over its own fake host, no code path to a host), runs it under Xvfb on a
# private session bus and waits for the line it writes when the page's script has set the title. Exit 0 only then.
# Needs: cargo, xvfb-run (xvfb, xauth), dbus-run-session (dbus-x11), timeout, and the Tauri build dependencies.
# NIKA_SMOKE_NO_SANDBOX=1 turns the WebKit sandbox off: only for a container without user namespaces, never in CI.
set -euo pipefail

if [[ "$(uname -s)" != Linux ]]; then
  echo "ui-smoke: Linux only (this is $(uname -s))." >&2
  exit 2
fi
for tool in cargo xvfb-run dbus-run-session timeout mktemp; do
  command -v "$tool" >/dev/null || { echo "ui-smoke: missing tool: $tool" >&2; exit 2; }
done

cd "$(dirname "${BASH_SOURCE[0]}")/.."
REPO="$PWD"

echo "== build the fakes app"
cargo build -p nika-app --features test-fakes --locked
APP_BIN="$REPO/target/debug/nika-app"
[[ -x $APP_BIN ]] || { echo "ui-smoke: $APP_BIN was not built" >&2; exit 1; }

WORK="$(mktemp -d)"
RUN_PID=
cleanup() {
  if [[ -n $RUN_PID ]]; then kill -TERM "$RUN_PID" 2>/dev/null || true; wait "$RUN_PID" 2>/dev/null || true; fi
  rm -rf "$WORK"
}
trap cleanup EXIT

# Throwaway HOME and dirs: the app never sees the real ones.
mkdir -m 700 "$WORK/home" "$WORK/nika-config" "$WORK/state" "$WORK/claude"
export HOME="$WORK/home" NIKA_CONFIG_DIR="$WORK/nika-config" XDG_STATE_HOME="$WORK/state" \
  CLAUDE_CONFIG_DIR="$WORK/claude" NO_AT_BRIDGE=1 GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1
unset XDG_CONFIG_HOME XDG_DATA_HOME TMUX TMUX_PANE
if [[ ${NIKA_SMOKE_NO_SANDBOX:-} == 1 ]]; then export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1; fi

echo "== run the app under Xvfb (limit 60 s)"
ERR="$WORK/app.err"
WANTED='nika-fakes: title Dashboard · nika (fake data)'
# Both streams: Ubuntu's xvfb-run runs the command with `2>&1`.
timeout -k 5 90 xvfb-run -a -s '-screen 0 1280x800x24' dbus-run-session -- "$APP_BIN" >"$ERR" 2>&1 &
RUN_PID=$!

FOUND=no
for _ in $(seq 1 120); do
  if grep -qxF "$WANTED" "$ERR"; then FOUND=yes; break; fi
  kill -0 "$RUN_PID" 2>/dev/null || break
  sleep 0.5
done

# Stop the process started here (timeout sends the signal to its whole group: Xvfb, bus, app).
kill -TERM "$RUN_PID" 2>/dev/null || true
wait "$RUN_PID" 2>/dev/null || true
RUN_PID=

if [[ $FOUND != yes ]]; then
  echo "ui-smoke: FAIL the page never set its title. Last 40 lines of the app's output:" >&2
  tail -n 40 "$ERR" >&2 || true
  exit 1
fi
echo "ui-smoke: PASS"
