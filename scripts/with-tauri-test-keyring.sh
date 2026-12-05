#!/usr/bin/env bash
set -euo pipefail

if [[ $# == 0 ]]; then
  printf 'Usage: %s COMMAND [ARGS...]\n' "$0" >&2
  exit 2
fi

isolated=$(mktemp -d "${TMPDIR:-/tmp}/agentic-keyring.XXXXXXXXXX")
trap 'rm -rf -- "$isolated"' EXIT
export XDG_DATA_HOME="$isolated/data"
export XDG_CONFIG_HOME="$isolated/config"
export XDG_RUNTIME_DIR="$isolated/runtime"
unset GNOME_KEYRING_CONTROL
mkdir -m 700 "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_RUNTIME_DIR"

# Activate the keyring on the private bus without starting desktop portals.
mkdir -m 700 "$isolated/services"
cp /usr/share/dbus-1/services/org.freedesktop.secrets.service "$isolated/services/"
cat >"$isolated/session.conf" <<'EOF'
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <auth>EXTERNAL</auth>
  <servicedir>services</servicedir>
  <policy context="default">
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF

dbus-run-session --config-file="$isolated/session.conf" -- xvfb-run --auto-servernum bash -c '
  set -e
  printf "%s" agentic-command-test-keyring | gnome-keyring-daemon --components=secrets --unlock >/dev/null
  gdbus call --session --dest org.freedesktop.secrets \
    --object-path /org/freedesktop/secrets --method org.freedesktop.Secret.Service.ReadAlias default >/dev/null
  exec "$@"
' bash "$@"
