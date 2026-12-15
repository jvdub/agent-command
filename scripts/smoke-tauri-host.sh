#!/usr/bin/env bash
set -euo pipefail

if [[ $# == 1 && $1 == --dev ]]; then
  command=(npm run tauri:dev)
  timeout=720
elif [[ $# == 2 && $1 == --binary ]]; then
  command=("$(realpath -- "$2")")
  timeout=30
else
  printf 'Usage: %s --dev | --binary PATH\n' "$0" >&2
  exit 2
fi

profile=$(mktemp -d "${TMPDIR:-/tmp}/agentic tauri.XXXXXXXXXX")
export AGENTIC_COMMAND_SMOKE_PROFILE="$profile"
app_session=
cleanup() {
  if [[ -n $app_session ]]; then
    kill -TERM -- "-$app_session" 2>/dev/null || true
    for _ in {1..10}; do
      if ! kill -0 -- "-$app_session" 2>/dev/null; then
        break
      fi
      sleep 0.2
    done
    kill -KILL -- "-$app_session" 2>/dev/null || true
    wait "$app_session" 2>/dev/null || true
  fi
  rm -rf -- "$profile"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Give Xvfb, the D-Bus session, and the app one process group to clean up.
setsid dbus-run-session -- xvfb-run --auto-servernum "${command[@]}" &
app_session=$!
deadline=$((SECONDS + timeout))
marker=webview-ready
if [[ ${AGENTIC_COMMAND_TERMINAL_STREAM_SMOKE:-} == 1 ]]; then
  marker=terminal-stream-ready
  deadline=$((SECONDS + 45))
fi
while ! cmp -s <(printf 'ready\n') "$profile/$marker"; do
  if [[ $marker == terminal-stream-ready && -s "$profile/terminal-stream-error" ]]; then
    cat "$profile/terminal-stream-error" >&2
    exit 1
  fi
  if ! kill -0 "$app_session" 2>/dev/null; then
    status=0
    wait "$app_session" || status=$?
    printf 'Tauri exited with code %s before writing %s\n' "$status" "$marker" >&2
    exit 1
  fi
  if ((SECONDS >= deadline)); then
    printf 'Terminal WebView did not write %s\n' "$marker" >&2
    exit 1
  fi
  sleep 0.2
done
if [[ $marker == terminal-stream-ready ]] && ! cmp -s <(printf 'https://example.test/terminal-guide\n') "$profile/terminal-opened-url"; then
  printf 'Expected one approved native opener request\n' >&2
  exit 1
fi
printf 'Terminal WebView wrote %s in the isolated profile\n' "$marker"
