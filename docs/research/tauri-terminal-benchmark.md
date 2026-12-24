# Native terminal benchmark

The original M1.4 comparison of Electron and Tauri is retained below. From M5.3 onward, the benchmark measures Tauri alone. It launches the app with fresh profiles and runs an interactive Node fixture through its real PTY and terminal renderer. The fixture produces a prompt and approximately 80 short numbered lines per second for eight seconds. It acknowledges a typed probe during the burst.

## Reproduce

Install Node.js 22, stable Rust, and the Tauri 2 system prerequisites. On Linux, also install `webkit2gtk-driver`, `dbus`, `xvfb`, and `xauth`. On Windows, use PowerShell 7 and the installed WebView2 runtime. Run from the checkout root.

```text
npm ci
npm run tauri:build
```

Windows uses Playwright to drive WebView2.

```powershell
node scripts/benchmark-desktop-terminal.mjs src-tauri/target/release/agentic-command.exe
```

Linux uses the native WebKitGTK driver for Tauri. The command below supplies an isolated headless desktop session.

```bash
dbus-run-session -- xvfb-run --auto-servernum node scripts/benchmark-desktop-terminal.mjs src-tauri/target/release/agentic-command
```

The optional final argument sets the number of trials. The default is three. Raw samples and medians are written as JSON to standard output. The [native benchmark workflow](../../.github/workflows/tauri-terminal-benchmark.yml) uploads one result per platform.

## Concurrent sessions, first editor open, and large Git scan

Append `3 --workloads` to the platform command above. Each trial uses a fresh app
profile and a synthetic Git workspace with 10,001 tracked files, 1,000 modified
files, and 1,000 untracked files. Fixture setup is outside the measurements.

| Median of three trials, Agentic Command v0.1.1 | Windows 11, installed | Ubuntu package, WSL2/Xvfb |
| --- | ---: | ---: |
| Open four sessions through the final prompt | 813 ms | 1,962 ms |
| Foreground input acknowledgement during four output bursts | 51 ms | 54 ms |
| Four sessions idle → streaming, summed process memory | 638 → 653 MiB | 822 → 830 MiB |
| First text-file click to rendered Monaco text | 330 ms | 532 ms |
| Git refresh to 2,000 changed rows in the DOM | 135 ms | 86 ms |

Both runs used the same Core i9-11950H machine. The Ubuntu figures describe its
headless WSL2 environment. Session launch timing starts after the automation driver
has attached, and the four approximately 80-line-per-second PTYs are started in
sequence. Editor timing includes lazy loading Monaco and reading the fixture file.
Git timing is a repeat scan after the workspace's automatic scan, so the index and
filesystem caches can be warm. Memory includes the WebView and fixture processes.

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
