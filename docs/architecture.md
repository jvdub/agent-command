# Architecture

Agentic Command is a Tauri 2 desktop application for interactive command-line AI harnesses. The application uses WebView2 on Windows and WebKitGTK on Ubuntu. The desktop host owns native operations and the Vite-bundled TypeScript renderer owns presentation and user interaction.

## Runtime boundaries

- `src-tauri/src/lib.rs` assembles the application, maintains its lifecycle and registers the native IPC commands.
- `src-tauri/src/platform.rs` and `platform/` expose narrowly scoped commands for terminal, profile, workspace and desktop operations. Command handlers validate the caller and translate requests to feature services.
- `src-tauri/src/features/sessions.rs` owns terminal sessions, process identity, input, bounded replay, lifecycle transitions and manual terminal ownership. `session_profile.rs` owns versioned session metadata and preferences.
- `src-tauri/src/features/workspace.rs`, `editor.rs` and `git_status.rs` implement workspace selection, file access, editing and Git status. The Git playbook commands validate the selected folder and running agent before sending user-approved prompts to that agent's terminal.
- `src-tauri/src/infrastructure/` provides native pseudo-terminal, process-scope, diagnostics and protected-history adapters. On Windows, the terminal process joins a Job Object during process creation. On Linux, cleanup uses process identity and pidfd support.
- `src/tauri-renderer/main.ts` mounts xterm.js and coordinates session selection and native output. Other modules in that directory own desktop controls, workspace browsing, Monaco editing and Git presentation. Modules under `src/renderer/` supply shared styles and renderer utilities, including Git playbooks.
- `src/tauri-renderer/native.ts` is the renderer's IPC boundary. It uses generated contracts under `generated/bindings.ts` and unwraps native results for the presentation layer.

## Native IPC and terminal delivery

Rust command definitions and their DTOs are the source of truth for TypeScript bindings. Register commands in the native command collector in `lib.rs`. Regenerate and check bindings after changing native contracts.

```bash
cargo test --release --locked --manifest-path src-tauri/Cargo.toml --lib export_ipc_bindings -- --ignored
git diff --exit-code -- src/tauri-renderer/generated/bindings.ts
npm run check
```

Terminal snapshots carry a cursor and are delivered through a Tauri channel. The renderer replays retained output, cancels stale reads and resynchronizes if its cursor falls behind the bounded retention window. Native session IDs identify running processes separately from durable session identities. Requests targeting an obsolete process are rejected.

Keep terminal, workspace and Git requests in their existing feature boundaries. Use blocking task adapters for filesystem and process work, keep directory traversal and document sizes bounded and return the data needed by the renderer.

## Profiles and security

The Tauri app uses its own per-user application-data directory. Saved preferences and session metadata are versioned JSON. Protected terminal history uses DPAPI on Windows or an unlocked Secret Service collection on Linux. History that cannot be protected is omitted from new persistent records. On relaunch, named sessions are restored as stopped. Diagnostics are rotating local logs with no telemetry.

The Tauri capability configuration is scoped to the local main window. The content security policy restricts resource and network access and the app denies remote navigation and additional WebView windows. External links are opened through validated native operations. The Explorer follows a selected session by requesting a workspace grant for its stored launch directory using the native session ID. Explicit folder selection remains available through the native picker. Workspace commands resolve paths against the current selected folder and reject escapes, including through symlinks or junctions. Explicit user consent governs Git prompt delivery to a running agent.

`features/harnesses.rs` resolves the supported harness IDs against the profile's
launcher overrides or the absolute directories on the desktop PATH. Windows
also checks the registered Codex package. Named harness sessions store the
harness ID and resolve its launcher on every start and restart. Custom and
legacy sessions keep their saved program. The native PTY owns process launch in
the selected working directory. A user-operated shell executes commands with
the user's local permissions.

`platform/desktop.rs` owns the native File menu and sends Settings and
Preferences actions to the main window. `appSettings.ts` owns those dialogs and
uses the typed IPC adapter for launcher selection and updates. The existing
profile stores appearance and launcher overrides. File Close uses the native
window-close request so the editor's unsaved-change guard runs before shutdown.

`features/gateway.rs` owns LiteLLM connection validation and model discovery.
The credential adapter stores the endpoint and key together in the OS credential
store under a profile-specific entry. IPC returns the endpoint and model IDs.
Saved sessions contain the selected model and endpoint, and a changed endpoint
invalidates the saved connection for restart. The host passes the credential
in the environment of the selected Codex process at launch. `codex_catalog.rs`
uses the local Codex app-server protocol for personal model discovery.

Native smoke test hooks require the `native-smoke` feature and an isolated smoke profile. Release packages omit that feature. See the [implementation plan](specs/tauri-implementation-plan.md) and [release checklist](release-checklist.md) for acceptance gates and test procedures.
