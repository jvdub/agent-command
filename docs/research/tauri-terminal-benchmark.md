# Native terminal benchmark

This is the M1.4 comparison of the Electron reference application and Tauri terminal slice. Use the same OS, machine, Node executable, and commit for each pair. The benchmark launches both desktop applications from fresh profiles, alternates their order, and runs the same interactive Node fixture through each real PTY and terminal renderer. The fixture produces a prompt and approximately 80 short numbered lines per second for eight seconds. It acknowledges a typed probe during the burst.

## Reproduce

Install Node.js 22, stable Rust, and the Tauri 2 system prerequisites. On Linux, also install `webkit2gtk-driver`, `dbus`, `xvfb`, and `xauth`. On Windows, use PowerShell 7 and the installed WebView2 runtime. Run from the checkout root.

```text
npm ci --ignore-scripts
node node_modules/electron/install.js
npm rebuild node-pty
npm run check:renderer-assets
npm run tauri:build
```

Windows uses Playwright to drive Electron and WebView2.

```powershell
node scripts/benchmark-desktop-terminal.mjs src-tauri/target/release/agentic-command.exe
```

Linux uses Playwright for Electron and the native WebKitGTK driver for Tauri. The command below supplies an isolated headless desktop session.

```bash
dbus-run-session -- xvfb-run --auto-servernum node scripts/benchmark-desktop-terminal.mjs src-tauri/target/release/agentic-command
```

The optional final argument sets the number of paired trials. The default is three. Raw samples and medians are written as JSON to standard output. The [native benchmark workflow](../../.github/workflows/tauri-terminal-benchmark.yml) uploads one result per platform.

## Measurements

| Field | Definition |
| --- | --- |
| `coldPromptMs` | Elapsed time from launching a fresh-profile app through the renderer displaying the PTY fixture's prompt. The measurement includes automation attach and launch-form interaction. |
| `idleMiB` | Sum of process working sets on Windows or RSS on Linux, sampled after the prompt becomes visible and the fixture has been idle for 750 ms. |
| `sustainedMiB` | The same process-tree measurement while the fixture emits continuous output, sampled one second after its burst marker becomes visible. |
| `loadedEchoMs` | Elapsed time from sending Enter on a typed probe to observing an acknowledgement in the terminal rows. The fixture emits a distinct marker only if its burst timer is active at receipt. An idle acknowledgement fails the trial. Polling occurs about every 25 ms. |

The process tree includes the application, attached WebView descendants, and the fixture subprocess. The sum may count shared pages more than once. The Linux driver uses a different control protocol than the Electron and Windows drivers, so startup and echo numbers include different automation overhead. Treat the results as directional. Electron launches the full reference application while Tauri launches the terminal slice. Repeat the same benchmark on the packaged builds during M5.2.

## Results and decision

Three local Windows trials verified the initial harness with Windows 11 Pro 10.0.26300 x64, an Intel Core i9-11950H, and Node v24.13.0. Electron ran from source and Tauri ran as a standalone release binary. These pilot medians predate the fixture's explicit loaded acknowledgement.

| Application | Cold prompt | Idle working set | Sustained working set | Loaded echo |
| --- | ---: | ---: | ---: | ---: |
| Electron | 759.0 ms | 529.6 MiB | 550.0 MiB | 45.6 ms |
| Tauri | 722.6 ms | 427.0 MiB | 461.5 MiB | 38.6 ms |

Record the native Windows and native Ubuntu workflow URLs, OS metadata, sample medians, and any failures here. Evaluate these results alongside the M1.2 and M1.3 lifecycle checks before closing milestone 1.
