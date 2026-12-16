# Agentic Command Tauri implementation plan

Replace the Electron desktop host with Tauri 2 on a dedicated implementation branch. Ship a fresh-install application for native Windows and native Linux. Preserve the current user workflows where listed below. The Tauri app starts with its own empty profile. Legacy profile import, encrypted history migration, installer upgrade compatibility, macOS, and WSL support are outside this project.

## Working agreement

- Start from the agreed Git baseline on `codex/tauri-rewrite`. Record the base commit and any source changes that were deliberately carried over. Preserve unrelated working-tree changes.
- Follow the milestones in order. One change should implement a coherent slice and include its acceptance evidence. When reporting completion, record the platform, commands run, results, and any remaining checks. A gate requiring both platforms stays open until both have run.
- Keep the existing Electron entry point and CI usable as a behavioral reference through the port. Remove Electron from the implementation branch at cutover, when the replacement gates pass. Use isolated profiles and disposable workspace fixtures throughout.
- Use the current [architecture notes](../architecture.md), [release checklist](../release-checklist.md), [Work Graph product model](work-graph-product-model.md), and [Git playbook spec](ask-agent-git-playbooks.md) to resolve behavior questions. Use existing tests as executable examples. Record any intentional user-visible deviations in the implementation change that introduces them.

## Target architecture

- Reuse `src/renderer` with xterm.js, Monaco, and existing styles. Add Vite for asset bundling and use TypeScript for new IPC code. Group new UI code by feature. Evaluate a React conversion separately after cutover.
- Add one `src-tauri` crate. Organize native code under `src-tauri/src/features` by sessions, workspace, Work Graph, and Managed Runs. Keep app assembly in `lib.rs`, Tauri integration in `platform`, and filesystem, process, and protection adapters in `infrastructure`. Extract crates when a headless entry point has a concrete consumer.
- Put validation and policy in feature services. Keep command handlers focused on DTO conversion, caller context, and service calls. Rust owns authoritative process and durable state. The renderer owns selections, drafts, and presentation state.
- Adapt the existing `src/renderer/agenticApp.js` API at the transport boundary. Keep raw Tauri calls inside the native bridge. Generate TypeScript request, response, error, and event contracts from Rust. Use Tauri Specta if the terminal slice verifies that the pinned versions support its contracts, including channel-bearing commands. Check generated binding drift in CI.
- Use commands for requests and snapshots, channels for ordered terminal output, and events for low-frequency invalidation. Session snapshots carry an output cursor. Define bounded replay, subscription replacement, and an explicit resync when the view falls behind. Keep stream IDs scoped to the owning session and window.
- Start with versioned JSON in a distinct app-data directory. Use serialized, atomic writes and explicitly persist completed state transitions. Store sensitive history and worker evidence only through OS-backed protection. When protection is unavailable, keep sensitive output in memory and omit it from persisted records and diagnostic logs. Keep Markdown and Git artifacts in their intended workspaces. Introduce SQLite only if a demonstrated storage requirement warrants a separate decision.
- Restrict capabilities to the local application window. Validate workspace access, path boundaries, process requests, and external URL schemes at native entry points. Use purpose-built commands for privileged operations. Deny remote navigation and preserve the distinction between a user-operated terminal and the bounded worker runtime.

## Milestones and acceptance gates

### 1. Prove the desktop host with one terminal

**Implement:** Scaffold the Tauri app and Vite build. Load the existing terminal UI through the new bridge. Port a single shell session with start, input, resize, output, exit, and stop. Put the PTY implementation behind a Rust adapter. Evaluate `portable-pty` for ConPTY on Windows and a native PTY on Linux. Use bounded output delivery and explicit process ownership.

**Reference:** `src/main/ptyRuntime.js`, `src/main/services/manualTerminalService.js`, `src/main/services/sessionService.js`, and `e2e/core-workflows.spec.js`.

**Gate:** On native Windows and Linux, launch from a path containing spaces, run an interactive shell, validate resize and Unicode across output chunks, paste multiline input, sustain output while resizing, and confirm exit status and cleanup of an owned child process on stop and app exit. Cover Windows PowerShell and a `.cmd` launcher plus a Linux shell. Measure the same terminal workload in Electron and Tauri and record startup time, memory, and responsiveness. Resolve terminal lifecycle or cleanup failures before starting the full port.

#### M1.1 — Launch the existing terminal view in Tauri

- **Deliver** a Tauri 2 scaffold, Vite entry point, documented development and build commands, and an isolated test profile. Load the existing terminal view and route it through a Tauri bridge with a minimal typed health command.
- **Verify** by running the documented development command on Windows and Linux and opening the terminal view. Build and run the desktop binary, check that its assets load without a Vite server, and confirm the health command succeeds and the test profile appears in its configured directory.

#### M1.2 — Run and stop one real shell session

- **Deliver** a PTY adapter and one session service that handles launch, working directory and arguments, input, resize, exit status, stop, and app shutdown.
- **Verify** using an interactive PowerShell, a fixture `.cmd` launcher, and a Linux shell. Use a working directory with spaces, check argument and directory round trips, paste two commands and see both markers, resize and check the shell's reported dimensions, then exit with a known nonzero code. Start a fixture child process and verify that both shell and child exit on stop and on app shutdown. Repeat with a missing executable and verify a structured launch error.

#### M1.3 — Stream output with a bounded buffer and typed IPC

- **Deliver** the terminal channel, snapshot cursor, bounded replay, and resync behavior through the renderer bridge. Generate bindings from Rust and record the Specta version and channel test result, or document the binding generator selected if the trial fails.
- **Verify** by emitting numbered output and deliberately splitting a Unicode character across chunks. Check ordering, correct decoding, and continued input and resize during the burst. Reconnect within the replay window and check for gaps or duplicates. Overflow the window and check for explicit resync with bounded memory. Regenerate bindings and run the TypeScript check.

#### M1.4 — Record the terminal decision

- **Deliver** a repeatable terminal smoke test, benchmark procedure, and results for both native platforms.
- **Verify** by running the same shell workload on Electron and Tauri on each machine. Record OS and build mode, time to a usable prompt, idle and sustained-output process-tree memory, and input echo latency. Include the M1.2 and M1.3 results and leave the milestone open if a native lifecycle check fails or lacks evidence.

### 2. Complete sessions and the desktop shell

**Implement:** Port session creation, switching, restart, close, process status, history restore, manual terminals, menus, theme, shortcuts, clipboard, and terminal links. Wire window lifecycle and diagnostics. Add the fresh profile format and protected storage adapter. Restore saved session metadata on launch and explicitly represent processes that ended with the previous app instance.

**Reference:** `src/main/window.js`, `src/main/services/sessionPersistenceService.js`, `src/renderer/sessionLifecycle.js`, `e2e/session-console-navigation.spec.js`, and `e2e/launcher-popover.spec.js`.

**Gate:** Multiple sessions and manual terminals stay isolated. Switching or remounting reconciles buffered output and does not duplicate subscriptions. A packaged relaunch restores preferences and session metadata. Test protected history with secure storage available and unavailable. Verify local diagnostics omit sensitive values and stopping one session leaves the others running.

#### M2.1 — Manage multiple sessions and manual terminals

- **Deliver** create, select, restart, close, and status for named sessions and manual terminals. Reuse the PTY adapter and reconnect logic from M1.
- **Verify** by starting two sessions and one manual terminal, writing a unique marker in each, and switching views repeatedly while they produce output. Assert that markers stay with their session, output appears once after remount, and stop or restart affects only the chosen session. Verify that a stale subscription cannot deliver output from the restarted process.

#### M2.2 — Restore the fresh profile and protect session history

- **Deliver** the distinct profile path, versioned JSON for preferences and session metadata, atomic writes, and an OS-backed adapter for protected history.
- **Verify** by changing preferences, producing a unique history marker, quitting the packaged app, and relaunching it. Confirm metadata and preferences return and old processes are shown as stopped. With protection available, confirm the marker is restored and absent in plaintext on disk. With protection unavailable, confirm new history is omitted from disk. Simulate an interrupted write and verify the previous complete document still loads.

#### M2.3 — Restore desktop controls

- **Deliver** window behavior, menus, theme switching, keyboard shortcuts, clipboard operations, and terminal links using native APIs where needed.
- **Verify** in both native WebViews by opening the launcher, changing and restoring theme, using menu and keyboard actions with terminal and dialog focus, copying and pasting Unicode, and opening an allowed link. Attempt a disallowed URL and remote navigation and confirm the app rejects both.

#### M2.4 — Record useful local diagnostics

- **Deliver** local diagnostics for startup, process lifecycle, IPC errors, and shutdown with bounded retention.
- **Verify** by triggering a launch error and a normal stop, checking both entries are useful, and forcing rotation with a small test limit. Use unique markers in terminal output and environment values and confirm they are absent from all diagnostic files.

### 3. Port workspace, editor, and Git workflows

**Implement:** Port workspace selection, file tree, Monaco open/edit/save, modified-files view, and the existing user-driven Git playbooks. Bring over path containment, bounded directory traversal, document limits, and current Git error handling. Use synthetic repositories for CI.

**Reference:** `src/main/services/workspaceFileService.js`, `src/main/ipc/registerWorkspaceIpcHandlers.js`, `src/renderer/features/gitPlaybooks`, `e2e/modified-files-drawer.spec.js`, and `e2e/ask-agent-git-playbook.spec.js`.

**Gate:** Open a workspace, edit and save a file, inspect modified files, and run the existing Git playbook scenarios on disposable repositories. Cover path traversal, symlink or junction escape, large directories, dirty working trees, and an operation failing midway. Verify Monaco workers load in the packaged native WebViews.

#### M3.1 — Select and browse a bounded workspace

- **Deliver** a native folder picker and a workspace service that grants scoped access and returns bounded directory results.
- **Verify** by selecting a fixture with nested folders and a large generated directory, checking ordering and excluded folders against the current UI, and asserting the result respects its limit. Request a parent path, an absolute path outside the root, and a symlink or junction pointing outside. Assert each is rejected by the native service.

#### M3.2 — Edit and save with Monaco

Include terminal file links in this slice. Resolve local paths and VS Code file URLs with the scoped workspace service, open at the requested line and column, and verify that links outside the selected root are rejected. M2.3 covers external web links.

- **Deliver** scoped open and save commands, document size checks, and Vite-bundled Monaco workers.
- **Verify** in packaged apps on Windows and Linux by opening a Unicode file, checking that a language worker responds, editing and saving, and reopening to compare content. Try to open an oversized file and save to an unwritable target. Check that each error reaches the UI, the previous file stays intact, and the failed save keeps the draft available.

#### M3.3 — Inspect changes and run existing Git playbooks

- **Deliver** the modified-files drawer and the existing user-driven Git playbooks with equivalent status and error handling.
- **Verify** on disposable repositories containing staged, unstaged, and untracked changes. Rerun the existing modified-files and playbook scenarios against the Tauri bridge. Inject a failing Git operation at an intermediate step and check the reported failure, resulting repository state, and preservation of unrelated changes.

### 4. Port Work Graph and Managed Runs

**Implement:** Port graph querying, editing, persistence, and session linking first. Then connect Managed Run views to the Rust domain through typed contracts. Port lifecycle and approval rules, workspace ownership, cancellation, usage accounting, retention, and evidence protection. Preserve the existing provider boundary and use deterministic fixture providers for CI. Port shared workflow rules once and keep transport-specific code in the bridge.

**Reference:** `src/main/services/workGraphService.js`, `src/main/services/managedRunService.js`, `src/main/services/taskSchedulerService.js`, `src/main/services/workerProviderRegistry.js`, `e2e/work-graph-journey.spec.js`, and `e2e/managed-run-native-workflow.spec.js`.

**Gate:** Create and reload a graph, link a session, and exercise the existing Work Graph journey. Use a fixture worker to verify the Managed Run lifecycle from approval through completion, cancellation, retry, and restart recovery. Verify approval limits, evidence retention, workspace isolation, and preservation of unrelated changes in disposable Git repos. Run a benign coding smoke test with the supported local providers before cutover and record unavailable providers as open checks.

#### M4.1 — Create, edit, and reload a Work Graph

- **Deliver** typed graph queries and mutations, graph persistence, and the existing graph UI connected to Rust.
- **Verify** by running the Work Graph workspace and journey scenarios. Create and edit a graph, reload the app, and check IDs and relationships are stable. Send an invalid mutation and confirm the graph and its persisted version stay intact.

#### M4.2 — Link a session to a graph

- **Deliver** graph-to-session linking, navigation, and invalidation when the linked session changes.
- **Verify** by linking a fixture session, opening it from the graph, restarting it, and relaunching the app. Check that the graph resolves the correct session in each state and handles a closed or missing session without linking to a different one.

#### M4.3 — Enforce Managed Run states and approvals

- **Deliver** the run lifecycle and approval rules in Rust, including the current Shape, Spec, and Tickets flows and their revision artifacts. Connect the existing review and approval UI through typed commands.
- **Verify** with fixture artifacts by advancing through a valid approval sequence, editing a revision that requires reapproval, and trying to advance early through the native bridge. Assert the valid path produces the expected artifacts, a stale approval is rejected, and no work is scheduled before the required approval.

- **Current implementation** The review UI captures the linked session conversation and scoped repository documentation. Rust verifies both sources before approval and again before Spec and Tickets changes. The run stores fingerprints and revision metadata. Raw previews stay in memory, and recapture after relaunch relies on protected session history. Committing approved documentation belongs to the run-owned worktree in M4.4.

#### M4.4 — Execute and recover a Managed Run

- **Deliver** the existing provider boundary, bounded workers, worktree ownership, scheduling, usage accounting, cancellation, retry, and recovery. Use deterministic local fixtures that edit disposable repositories and report controlled outcomes.
- **Verify** with a successful fixture, a fixture that fails once, and a fixture that blocks until cancelled. Assert recorded transitions, attempt counts, usage totals, and child cleanup. Interrupt the app during a run and confirm recovery reports a consistent state without launching duplicate work. Check that worktree operations preserve unrelated edits and respect the approved scope.

- **Current implementation** Execution starts only after approval of the exact Tickets revision. One worker runs at a time in a detached worktree with the approved Shape documentation committed. The journal retains attempts and usage. A restarted app reports interrupted work without resuming it, and Linux blocks retry of an interrupted execution until worker cleanup can be confirmed. Live provider and Windows launcher checks remain open for M4.5.

#### M4.5 — Protect evidence and verify the full workflow

- **Deliver** protected evidence storage, retention, and graph-to-run status updates. Port the native workflow smoke scenario to Tauri.
- **Verify** by completing a fixture run from the UI and checking status in both graph and run views. Confirm evidence can be read with protection available, is omitted from disk when protection is unavailable, and retention removes only eligible artifacts. Run a benign coding task with each supported local provider on a disposable repository. Record provider and platform results and keep unavailable checks open.

- **Current implementation** Worker evidence uses OS-backed protection with a bounded in-memory fallback. Retention runs at profile open and removes only eligible artifacts older than 30 days. The review UI loads evidence on demand and Work Graph reflects the same native execution status. The native workflow uses disposable repositories and deterministic worker fixtures.
- **Live provider checks** Codex 0.178.0-alpha.5 on Windows launched and responded but did not create the requested fixture file. Codex 0.137.0 on Ubuntu under WSL returned a failed worker outcome on the same task. Claude and OpenCode executables were unavailable on both test hosts. The live provider gate remains open.

### 5. Package and cut over

**Implement:** Make the Tauri app the default dev and release entry point. Package a Windows installer and a Linux package for the chosen supported distro. Update the README, release checklist, privacy documentation, and third-party notices for the new runtime. Remove Electron dependencies, preload generation, and Electron launcher code after the replacement tests cover the ported workflows. Keep useful renderer tests and fixtures.

**Gate:** Build the desktop package in Windows and Linux CI. Run formatter, Clippy, Rust tests, TypeScript checks, binding drift checks, renderer tests with mocked IPC, and native app smoke tests with WebDriver or an equivalent native harness. On clean machines, install and launch as a regular user, verify runtime prerequisites, run a terminal and open/edit/save a workspace file, then uninstall. Verify profile isolation and repeat the terminal performance measurements with the packaged build. Document the tested OS versions and package types.

#### M5.1 — Build and test native packages in CI

- **Deliver** Windows and Linux jobs that run Rust formatting, Clippy, Rust tests, TypeScript, binding drift, mock IPC renderer tests, and native workflow smoke checks. Publish the Windows installer and the selected Linux release package as CI artifacts.
- **Verify** by running both jobs and opening both package artifacts. Deliberately change a generated binding in a local check and confirm drift fails. Confirm native smoke checks use the built app and an isolated profile and attach useful logs on failure.

- **Package targets** Windows x64 uses a per-user NSIS installer. Ubuntu 24.04 amd64 uses a Debian package. Hosted CI extracts each artifact, verifies its executable matches the release build, and launches it with an isolated profile. Clean installation and uninstall are covered by M5.2.

#### M5.2 — Validate clean installs and performance

- **Deliver** a release verification record naming the OS versions, package types, prerequisites, and install and uninstall steps.
- **Verify** on clean Windows and Linux machines with regular-user accounts. Install from CI, start a terminal, open and save a workspace file, restart the app, and uninstall. On a test machine with an Electron profile, confirm the fresh Tauri profile is separate and the Electron profile is untouched. Repeat the M1.4 measurements with installed builds and record the results.

#### M5.3 — Switch the default entry point and retire Electron

- **Deliver** Tauri as the default development and release entry point. Update setup, privacy, release, and third-party documentation. Remove Electron dependencies, launcher, preload generation, and obsolete wiring after the equivalent native coverage passes.
- **Verify** from a clean checkout by following the updated README and running both CI jobs after cleanup. Confirm the default command starts Tauri and the package and runtime dependency declarations no longer include Electron or `node-pty`. Rerun the terminal, editor, graph, and fixture Managed Run smoke workflows on the final packages.

## First implementation assignment

Implement stories M1.1 through M1.4 in order. Each story depends on the preceding story within its milestone unless its required interfaces are already available. Later milestones depend on the preceding milestone's gate. Submit a launchable Tauri build with one working terminal slice, a documented dev command, a reproducible lifecycle smoke test, and a short report with the Windows and Linux results. Open explicitly named follow-ups for checks that require a different machine or for unresolved ConPTY, WebView, or binding behavior. The report should say whether the terminal implementation is ready to build on.
