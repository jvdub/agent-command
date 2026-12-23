#!/usr/bin/env bash
set -euo pipefail

# The chooser automation always runs inside a fresh X11 and D-Bus session.
exec env -u WAYLAND_DISPLAY GDK_BACKEND=x11 xvfb-run -a dbus-run-session -- bash -c '
  set -euo pipefail
  export AGENTIC_EDITOR_PRIVATE_X11=1
  openbox >/dev/null 2>&1 &
  wm=$!
  trap "kill $wm 2>/dev/null || true" EXIT
  sleep .5
  node scripts/smoke-installed-editor-ubuntu.mjs "$@"
' editor-smoke "$@"
