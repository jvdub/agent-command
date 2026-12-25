# Agentic Command

Desktop application for interactive agent CLIs running inside a real pseudo-terminal. The default runtime is Tauri 2 with a Rust host and a TypeScript renderer.

## Tauri setup and development

The native app keeps two local diagnostic logs of up to 1 MiB each in the application profile, named `agentic-command.log` and `agentic-command.log.1`. They record startup, session lifecycle, terminal request failures and shutdown using timestamps, event names, session IDs, exit codes and error categories. Logging is best-effort, so a busy or unavailable disk can cause events to be dropped.

Install Node.js 22, stable Rust, and the [Tauri 2 system prerequisites](https://v2.tauri.app/start/prerequisites/) for native Windows or Linux. Install the dependencies with `npm ci` and run `npm start` (or `npm run dev`). Create and switch between named shells, each with its own working directory. Enter launch arguments as a JSON array of strings. A manual terminal uses its owning session's working directory and closes when the owner stops, restarts, closes, or exits. On Linux, process cleanup requires a kernel with pidfd support and covers processes in the terminal's OS session. On Windows, each shell starts inside a Job Object that also owns its descendants.

Ubuntu development builds require `libssl-dev` alongside the Tauri system dependencies.

Run `npm run tauri:build` for a standalone binary under `src-tauri/target/release`. On Windows, use `pwsh -File scripts/smoke-tauri-host.ps1 -Binary <path>` for the standalone smoke test and `pwsh -File scripts/smoke-tauri-host.ps1 -Dev` for development mode. On Linux, use `bash scripts/smoke-tauri-host.sh --binary <path>` and `bash scripts/smoke-tauri-host.sh --dev`. The Linux harness starts its own D-Bus session and Xvfb display. Both harnesses use a unique temporary application profile.

Run the native PTY tests with `cargo test --release --locked --manifest-path src-tauri/Cargo.toml --lib`. For a packaged app window-close check, build with `npm run tauri:build -- --features native-smoke` and pass the binary to `pwsh -File scripts/smoke-tauri-terminal-exit.ps1 -Binary <path>`. On headless Linux, run that script under Xvfb as well.

After changing a Rust IPC contract, run `cargo test --release --locked --manifest-path src-tauri/Cargo.toml --lib export_ipc_bindings -- --ignored` to regenerate the renderer bindings. The native terminal uses Tauri Specta and Specta 2.0.0-rc.26 with Specta TypeScript 0.0.13. These pinned versions generate a typed channel argument for terminal output. For the Windows CI streaming smoke, build with `npm run tauri:build -- --features native-smoke` and run `./scripts/smoke-tauri-host.ps1 -Binary ./src-tauri/target/release/agentic-command.exe -Stream`. It exercises PowerShell through ConPTY and WebView2 without a debugger. On a Windows desktop, run `node scripts/smoke-tauri-terminal-stream.mjs` to verify ordered Unicode output, replay after reloading the WebView, input and resize during a sustained stream, and recovery after a paused renderer falls past the capped replay window. This test opens a temporary loopback DevTools endpoint on its own WebView instance. On Linux, build with `npm run tauri:build -- --features native-smoke` and run `AGENTIC_COMMAND_TERMINAL_STREAM_SMOKE=1 bash scripts/smoke-tauri-host.sh --binary ./src-tauri/target/release/agentic-command` to verify ordered Unicode output and shell exit in WebKit.

Tauri uses a fresh app profile separate from the Electron profile. The default path is %APPDATA%/com.jvdub.agentic-command.tauri on Windows and ${XDG_DATA_HOME:-$HOME/.local/share}/com.jvdub.agentic-command.tauri on Ubuntu. No profile migration runs on startup. It saves named session labels, launch programs, arguments, working directories, and preferences in versioned JSON. Sessions reopen as stopped and manual terminals belong to the running app. The bounded terminal output is protected by Windows DPAPI or by a key in an unlocked Linux Secret Service collection. When protection is unavailable, newly captured output is omitted from disk and existing ciphertext is retained for surviving sessions. A full retained-history budget may also leave new histories out of the profile. Treat stored launch arguments as ordinary local metadata.

Open the session launcher with **Ctrl+Shift+N**. With terminal focus, **Ctrl+F** opens Find, **Ctrl+V** pastes from the desktop clipboard, and **Ctrl+C** copies the current selection or interrupts the shell when there is no selection. The Terminal menu and the terminal context menu expose the same copy, paste, and find actions. The theme follows System, Light, or Dark in the desktop profile. A second launch restores the existing desktop window.

With a `native-smoke` build, run `node scripts/smoke-tauri-profile.mjs <binary>` on Windows for the protected relaunch check. On Linux, run it through `bash scripts/with-tauri-test-keyring.sh node scripts/smoke-tauri-profile.mjs <binary>` with GNOME Keyring, D-Bus, and Xvfb installed. Add `--unavailable` to the profile smoke command to test omission of newly captured output. On headless Linux, run that mode under D-Bus and Xvfb.

## Platform support

Download the Windows installer or Ubuntu Debian package from [GitHub Releases](https://github.com/jvdub/agent-command/releases). Each release includes SHA-256 checksums. Windows installers through v0.1.3 are unsigned. The release workflow requires a trusted Windows signature for subsequent releases.

The Tauri package targets are native Windows 11 x64 (per-user NSIS installer, Microsoft Edge WebView2 Runtime) and Ubuntu 24.04 LTS amd64 (Debian package, WebKitGTK 4.1 and GTK 3). Git is required for repository features. macOS, WSL/WSLg and other Linux distributions are outside the verified release targets.

Build the supported installer on its native host with `npm run build -- --bundles nsis` on Windows or `npm run build -- --bundles deb` on Ubuntu. Packages appear under `src-tauri/target/release/bundle`. For production builds omit the `native-smoke` feature. See [release verification](docs/research/tauri-release-verification.md) for installed checks and outstanding platform verification.

## Interactive harnesses

Install Codex, Claude Code or OpenCode and make the executable available on your desktop PATH. Select **New session**, choose an available harness or a custom shell, and browse to a working directory. Use **Advanced options** for the executable, optional quoted command arguments and Git prompt access. Switch sessions in the sidebar and use **+ Shell** to open a manual terminal alongside a running session. Agentic Command advertises an xterm-compatible terminal and uses direct mode automatically for the Windows Codex desktop-bundled CLI. Each session opens on the **Agent** tab. Switch to **Files** for the Explorer, which follows the selected session's working directory, including restored sessions. Browse files and edit them in Monaco, inspect Git status, or use **Open folder** to choose a different folder. Switching tabs keeps the terminal running and preserves open file edits. Enable **Allow Git playbooks to send prompts to this agent** at launch to use the user-reviewed Git prompt composer when the running agent and selected folder match.

See [architecture](docs/architecture.md), [privacy](PRIVACY.md), and the [release checklist](docs/release-checklist.md).

## Native quality checks

Run these commands after installing the development dependencies.

```bash
npm run check
npm test -- --runInBand
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --release --locked --manifest-path src-tauri/Cargo.toml --all-targets --features native-smoke -- -D warnings
cargo test --release --locked --manifest-path src-tauri/Cargo.toml --lib
cargo test --release --locked --manifest-path src-tauri/Cargo.toml --lib export_ipc_bindings -- --ignored
git diff --exit-code -- src/tauri-renderer/generated/bindings.ts
npx --no-install tsc -p tsconfig.tauri.json --noEmit
node --experimental-strip-types --test scripts/test-tauri-desktop-shortcuts.mjs scripts/test-tauri-editor-links.mjs scripts/test-tauri-native.mjs
```

The [native host workflow](.github/workflows/tauri-host.yml) runs the OS-specific smoke tests, builds release packages and invokes the installed lifecycle checks. Use its commands when reproducing a platform failure locally.
