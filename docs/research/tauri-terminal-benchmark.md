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

### Native Ubuntu

The Ubuntu 24.04 x64 runner completed three paired trials at `fa78d38` with kernel `7.0.0-1020-azure`, an AMD EPYC 7763, and Node v22.23.5. Electron ran from source and Tauri ran as a standalone release binary. Run the Linux command above with `CI=true` to reproduce the runner launch flags. The raw samples are in the [native Ubuntu benchmark job](https://github.com/jvdub/agent-command/actions/runs/47364637596/job/145150983890).

| Application | Cold prompt | Idle RSS | Sustained RSS | Loaded echo |
| --- | ---: | ---: | ---: | ---: |
| Electron | 658.2 ms | 700.5 MiB | 717.9 MiB | 32.2 ms |
| Tauri | 1095.0 ms | 605.5 MiB | 629.4 MiB | 34.3 ms |

### Native Windows

A physical Windows 11 Pro 10.0.26300 x64 machine completed three paired trials at `fa78d38` with an Intel Core i9-11950H and Node v24.13.0. Electron ran from source and Tauri ran as a freshly built standalone release binary. From that checkout, run `npm run tauri:build` followed by `node scripts/benchmark-desktop-terminal.mjs src-tauri/target/release/agentic-command.exe 3`.

| Application | Cold prompt | Idle working set | Sustained working set | Loaded echo |
| --- | ---: | ---: | ---: | ---: |
| Electron | 1434.9 ms | 526.1 MiB | 549.4 MiB | 49.4 ms |
| Tauri | 1569.0 ms | 433.9 MiB | 461.9 MiB | 36.4 ms |

The hosted Windows run timed out waiting for the Electron prompt. Electron logged that the session started with a valid executable and working directory, but xterm showed no fixture output. The failure occurred before the runner measured Tauri. [Hosted Windows benchmark job](https://github.com/jvdub/agent-command/actions/runs/47363655192/job/145147549934)

### Decision

The Tauri terminal slice used less memory on both hosts. Its median time to the prompt was higher on both, and loaded echo latency varied by platform. Continue with the sessions milestone. The native host jobs passed development and standalone launch, PTY lifecycle, streamed output, and window-close cleanup on Windows and Ubuntu at the measured revision. The physical Windows WebView2 smoke also verified resize during sustained output, ordered replay after reload, and recovery after overflowing the replay buffer. Recheck startup and memory with comparable feature coverage and installed builds during M5.2. [Native host verification](https://github.com/jvdub/agent-command/actions/runs/47364637666)
