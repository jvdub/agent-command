#!/usr/bin/env bash
set -euo pipefail

if [[ $# == 0 ]]; then
  printf 'Usage: %s COMMAND [ARGS...]\n' "$0" >&2
  exit 2
fi

isolated=$(mktemp -d "${TMPDIR:-/tmp}/agentic-keyring.XXXXXXXXXX")
cleanup() {
  if mountpoint -q "$isolated/runtime/doc"; then
    fusermount3 -u "$isolated/runtime/doc" 2>/dev/null || true
  fi
  rm -rf -- "$isolated"
}
trap cleanup EXIT
export XDG_DATA_HOME="$isolated/data"
export XDG_CONFIG_HOME="$isolated/config"
export XDG_RUNTIME_DIR="$isolated/runtime"
unset GNOME_KEYRING_CONTROL
mkdir -m 700 "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_RUNTIME_DIR"

dbus-run-session -- xvfb-run --auto-servernum bash -c '
  set -e
  printf "%s" agentic-command-test-keyring | gnome-keyring-daemon --components=secrets --unlock >/dev/null
  gdbus call --session --dest org.freedesktop.secrets \
    --object-path /org/freedesktop/secrets --method org.freedesktop.Secret.Service.ReadAlias default >/dev/null
  exec "$@"
' bash "$@"
