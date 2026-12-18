#!/usr/bin/env bash
set -euo pipefail
if [[ ${GITHUB_ACTIONS:-} != true || ${EUID} == 0 ]]; then
  echo 'Run this installer lifecycle check as a regular user on a disposable GitHub Actions runner.' >&2
  exit 2
fi
shopt -s nullglob
packages=("$1"/*.deb)
[[ ${#packages[@]} == 1 ]]
package=$(realpath -- "${packages[0]}")
[[ $(dpkg-deb -f "$package" Package) == agentic-command ]]
if dpkg-query -W -f='${db:Status-Status}' agentic-command 2>/dev/null | grep -qx installed; then
  echo 'The runner already has Agentic Command installed.' >&2
  exit 1
fi

cat /etc/os-release
sha256sum "$package"
remove_package() {
  sudo apt-get remove -y agentic-command
  [[ ! -e /usr/bin/agentic-command ]]
  for launcher in "${launchers[@]}"; do [[ ! -e "$launcher" ]] || return 1; done
}
launchers=()
trap remove_package EXIT
sudo apt-get update
sudo apt-get install -y dbus xvfb xauth webkit2gtk-driver xdotool python3-pyatspi openbox "$package"
[[ -x /usr/bin/agentic-command ]]
mapfile -t launchers < <(dpkg-query -L agentic-command | grep -E "^/usr/share/applications/[^/]+\.desktop$")
[[ ${#launchers[@]} -eq 1 && -f ${launchers[0]} ]]
bash scripts/smoke-tauri-host.sh --binary /usr/bin/agentic-command
bash scripts/smoke-tauri-host.sh --binary /usr/bin/agentic-command
dbus-run-session -- xvfb-run --auto-servernum node scripts/smoke-installed-profile.mjs /usr/bin/agentic-command
bash scripts/smoke-installed-editor-ubuntu.sh /usr/bin/agentic-command
AGENTIC_BENCHMARK_OUTPUT=install-logs/benchmark.json dbus-run-session -- xvfb-run --auto-servernum node scripts/benchmark-desktop-terminal.mjs /usr/bin/agentic-command 3 --tauri-only
trap - EXIT
remove_package
profile="${XDG_DATA_HOME:-$HOME/.local/share}/com.jvdub.agentic-command.tauri"
if [[ -d $profile ]]; then echo 'Tauri profile retained after uninstall.'; fi
echo 'Debian package installed, launched twice, and removed the application and launcher.'
