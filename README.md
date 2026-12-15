# Agentic Command

## Tauri development preview

The preview keeps two local diagnostic logs of up to 1 MiB each in the application profile, named `agentic-command.log` and `agentic-command.log.1`. They record startup, session lifecycle, terminal request failures and shutdown using timestamps, event names, session IDs, exit codes and error categories. Logging is best-effort, so a busy or unavailable disk can cause events to be dropped.

Install Node.js 22, stable Rust, and the [Tauri 2 system prerequisites](https://v2.tauri.app/start/prerequisites/) for native Windows or Linux. Install the preview dependencies with `npm ci --ignore-scripts` and run `npm run tauri:dev`. Create and switch between named shells, each with its own working directory. Enter launch arguments as a JSON array of strings. A manual terminal uses its owning session's working directory and closes when the owner stops, restarts, closes, or exits. On Linux, process cleanup requires a kernel with pidfd support and covers processes in the terminal's OS session. On Windows, each shell starts inside a Job Object that also owns its descendants.

Run `npm run tauri:build` for a standalone binary under `src-tauri/target/release`. On Windows, use `pwsh -File scripts/smoke-tauri-host.ps1 -Binary <path>` for the standalone smoke test and `pwsh -File scripts/smoke-tauri-host.ps1 -Dev` for development mode. On Linux, use `bash scripts/smoke-tauri-host.sh --binary <path>` and `bash scripts/smoke-tauri-host.sh --dev`. The Linux harness starts its own D-Bus session and Xvfb display. Both harnesses use a unique temporary application profile.

Run the native PTY tests with `cargo test --release --locked --manifest-path src-tauri/Cargo.toml --lib`. For a packaged app window-close check, build with `npm run tauri:build -- --features native-smoke` and pass the binary to `pwsh -File scripts/smoke-tauri-terminal-exit.ps1 -Binary <path>`. On headless Linux, run that script under Xvfb as well.

After changing a Rust IPC contract, run `cargo test --release --locked --manifest-path src-tauri/Cargo.toml --lib export_ipc_bindings -- --ignored` to regenerate the renderer bindings. The terminal preview uses Tauri Specta and Specta 2.0.0-rc.26 with Specta TypeScript 0.0.13. These pinned versions generate a typed channel argument for terminal output. For the Windows CI streaming smoke, build with `npm run tauri:build -- --features native-smoke` and run `./scripts/smoke-tauri-host.ps1 -Binary ./src-tauri/target/release/agentic-command.exe -Stream`. It exercises PowerShell through ConPTY and WebView2 without a debugger. On a Windows desktop, run `node scripts/smoke-tauri-terminal-stream.mjs` to verify ordered Unicode output, replay after reloading the WebView, input and resize during a sustained stream, and recovery after a paused renderer falls past the capped replay window. This test opens a temporary loopback DevTools endpoint on its own WebView instance. On Linux, build with `npm run tauri:build -- --features native-smoke` and run `AGENTIC_COMMAND_TERMINAL_STREAM_SMOKE=1 bash scripts/smoke-tauri-host.sh --binary ./src-tauri/target/release/agentic-command` to verify ordered Unicode output and shell exit in WebKit.

Desktop wrapper for interactive agent CLIs running inside a real pseudo-terminal.

The Tauri preview uses a fresh app profile separate from Electron. It saves named session labels, launch programs, arguments, working directories, and preferences in versioned JSON. Sessions reopen as stopped and manual terminals belong to the running app. The bounded terminal output is protected by Windows DPAPI or by a key in an unlocked Linux Secret Service collection. When protection is unavailable, newly captured output is omitted from disk and existing ciphertext is retained for surviving sessions. A full retained-history budget may also leave new histories out of the profile. Treat stored launch arguments as ordinary local metadata.

Open the session launcher with **Ctrl+Shift+N**. With terminal focus, **Ctrl+F** opens Find, **Ctrl+V** pastes from the desktop clipboard, and **Ctrl+C** copies the current selection or interrupts the shell when there is no selection. The Terminal menu and the terminal context menu expose the same copy, paste, and find actions. The theme follows System, Light, or Dark in the desktop profile. A second launch restores the existing desktop window.

With a `native-smoke` build, run `node scripts/smoke-tauri-profile.mjs <binary>` on Windows for the protected relaunch check. On Linux, run it through `bash scripts/with-tauri-test-keyring.sh node scripts/smoke-tauri-profile.mjs <binary>` with GNOME Keyring, D-Bus, and Xvfb installed. Add `--unavailable` to the profile smoke command to test omission of newly captured output. On headless Linux, run that mode under D-Bus and Xvfb.

## Platform support

Agentic Command v1 is tested and supported on native Windows and native Linux.
macOS and WSL/WSLg are not release targets yet.

## What it does

- Starts an agent command in a chosen working directory.
- Supports multiple concurrent sessions, each with its own PTY process.
- Preserves interactive terminal behavior through `node-pty`, including prompts, permission requests, and follow-up questions.
- Keeps a persistent left sidebar for launching, switching, restarting, and removing sessions.
- Opens the selected agent terminal beside workspace changes and manual shell terminals.
- Supports quick-open workspace navigation, modified-file inspection, and in-app file editing.
- Surfaces per-session attention states so you can quickly triage which agents need input.
- Supports system, light, and dark appearance modes.
- Runs human-approved Managed Runs with independent implementation and verification workers.
- Routes Managed Run roles through configurable provider/model tiers and records available token usage.

## Multi-session architecture

The app now uses a session manager model instead of a single global PTY.

- Main process (`src/main.js`):
  - Maintains a `Map` of sessions keyed by `sessionId`.
  - Spawns one `node-pty` process per session.
  - Routes terminal events as payloads that include `sessionId`.
  - Exposes `sessions:list` and emits `sessions:changed` for live command-center updates.
  - Handles `session:write`, `session:resize`, and `session:stop` per session.
- Preload bridge (`src/preload.js`):
  - Exposes a multi-session IPC API (`listSessions`, `startSession`, `stopSession(sessionId)`, `writeToSession(sessionId, input)`, `resizeSession(sessionId, size)`).
  - Exposes event subscriptions for session stream and session list changes.
- Renderer (`src/renderer/app.js` + `src/renderer/index.html`):
  - Implements a persistent sidebar plus a split terminal and workspace view.
  - Stores session metadata and output buffers per `sessionId`.
  - Derives attention states from PTY output heuristics: permission prompts, question prompts, idle sessions, and errors.
  - Clicking a session tab switches the active terminal without tearing down running sessions.

## Current target

The default command target is `claude`, which starts a normal interactive Claude CLI session when available in your shell. The command field stays editable so you can swap in a different agent later.

## Managed Runs

Managed Runs automate the mechanical orchestration loop without keeping a premium parent agent alive. A capable worker creates a structured plan, the user edits and approves it, and Agentic Command then runs one bounded implementation task at a time. Every implementation attempt receives an independent read-only verification, failed verification can feed a bounded retry, and a final integration verifier checks the complete mission before human acceptance.

Managed Runs never commit, push, delete files, publish, or open pull requests. Planning and verification workers are read-only; only implementation workers receive workspace-write access.

When a selected target folder is not yet a Git repository, Agentic Command asks before running `git init`. Cancelling the prompt leaves the folder unchanged.

Codex, Claude Code, and OpenCode adapters are available. Model assignments use role/tier configuration. When a resolved model differs from the provider default, Agentic Command launches the CLI with `--model <resolved-model>`; the flag is omitted for the configured default.

Optional environment configuration:

```text
AGENTIC_MANAGED_DEFAULT_PROVIDER=codex
AGENTIC_MANAGED_CODEX_DEFAULT_MODEL=
AGENTIC_MANAGED_CODEX_ECONOMY_MODEL=
AGENTIC_MANAGED_CODEX_STANDARD_MODEL=
AGENTIC_MANAGED_CODEX_PREMIUM_MODEL=
AGENTIC_MANAGED_LOCAL_URL=http://127.0.0.1:11434
AGENTIC_MANAGED_LOCAL_MODEL=qwen2.5-coder:7b
```

Equivalent `CLAUDE` and `OPENCODE` default/tier model variables are supported. See `docs/specs/managed-runs/` for lifecycle, safety, routing, and acceptance requirements.

## Run

```bash
npm install
npm start
```

To prefill the app with a startup directory, pass it as an argument:

```bash
npm start -- /absolute/path/to/project
```

## Claude examples

Start a normal interactive session:

```bash
claude
```

Resume the latest session:

```bash
claude --continue
```

Start interactively and send the first prompt immediately:

```bash
claude -i "Audit this repo and suggest the smallest fix"
```

## Notes

- The wrapped command runs as if you started it in that directory in a terminal.
- On Linux, Electron needs a display server. In headless environments you will need something like Xvfb to launch the desktop window.
- Session tabs remain visible after exit so you can inspect terminal output and exit status.
- Session metadata is stored in Electron's per-user application-data directory.
- Terminal history is encrypted with Electron's OS-backed safe storage before it is written to disk. On Linux, this requires a supported desktop keyring; Electron's `basic_text` fallback is treated as unprotected. If protected storage is unavailable, terminal output is not persisted.
- Removing a stopped session also removes its stored history.
- Use the sidebar tools to copy diagnostics, open the local data folder, or clear all stopped-session history.
- See `PRIVACY.md`, `THIRD_PARTY_NOTICES.md`, and `docs/release-checklist.md` before distributing a release.

## Quality checks

```bash
npm run check
npm test -- --runInBand
npm run test:e2e
```

The Electron end-to-end suite covers session launch and terminal I/O, manual terminals, quick-open, modified files, themes, restart and restore behavior, and command failure handling.

## Architecture Docs

- See `docs/architecture.md` for runtime boundaries, IPC registrar ownership, preload contract sync flow, and extension guidance.
