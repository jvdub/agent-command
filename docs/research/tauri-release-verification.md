# Tauri release verification

Use the x64 Windows NSIS installer and the amd64 Ubuntu 24.04 Debian package from the same successful Tauri desktop host run. Record the run URL, commit, installer SHA-256, exact OS build, runtime versions, and test account type for each clean install.

| Platform | Package | Runtime and tooling | Local package check |
| --- | --- | --- | --- |
| Windows 11 x64 | Per-user NSIS setup executable | Microsoft Edge WebView2 Runtime. Git for workspace history and Managed Run worktrees. | Windows 11 Pro build 26300.10253. Extracted with 7-Zip and launched with an isolated profile. |
| Ubuntu 24.04 amd64 | Debian package | WebKitGTK 4.1, GTK 3, and Git declared in the package. A desktop Secret Service is used for protected evidence when available. | Ubuntu under WSL with Xvfb. Inspected with dpkg-deb, extracted, and launched with an isolated profile. |

The WebView2 runtime installer behavior is documented in the [Tauri Windows installer guide](https://v2.tauri.app/distribute/windows-installer/). The [Tauri Debian packaging guide](https://v2.tauri.app/distribute/debian/) covers the generated desktop entry and dependencies.

## Clean install checks

1. Use a clean desktop or restored VM snapshot with no Agentic Command installation. Test the app from a regular user account. On Windows, run the setup executable for the current user. On Ubuntu, use an authorized administrator to install the local package with `sudo apt install ./<package>.deb`, then launch the app as the regular user.
2. Launch Agentic Command from the application menu and wait for the terminal view. Start the default shell and run a harmless command that prints a distinct marker. Open a disposable folder, edit and save a UTF-8 file, and confirm the saved content on disk.
3. Exit and relaunch from the application menu. Verify the prior session is listed as stopped, and reopen the saved file.
4. In a separate profile-isolation test, close Electron and record hashes of the existing profile files before first launching Tauri. On Windows, compare `%APPDATA%\agentic-command` with the Tauri directory `%APPDATA%\com.jvdub.agentic-command.tauri`. On Ubuntu, Electron uses `${XDG_CONFIG_HOME:-$HOME/.config}/agentic-command` and Tauri uses `${XDG_DATA_HOME:-$HOME/.local/share}/com.jvdub.agentic-command.tauri`. Confirm the existing Electron hashes are unchanged.
5. Run the [terminal benchmark](tauri-terminal-benchmark.md) with the installed Tauri executable and Electron reference from the same checkout. Retain raw samples and medians.
6. Uninstall using Windows Installed Apps or `sudo apt remove agentic-command` on Ubuntu. Confirm the launcher and executable are gone. Record whether profile data remains. Preserve the Electron profile.

## Supplemental Windows benchmark

Three paired trials on Windows 11 Pro x64 build 26300.10253, Node 24.13.0, and Intel Core i9-11950H used a locally extracted NSIS executable and fresh benchmark profiles. The installer was built from the M5.1 packaging worktree before the hosted builds. The cold-prompt samples were 2,028.9, 686.2, and 739.6 ms for Electron and 712.4, 696.6, and 694.2 ms for Tauri. This measures the release payload before installation.

| App | Cold prompt | Idle working set | Sustained working set | Loaded echo |
| --- | ---: | ---: | ---: | ---: |
| Electron reference | 739.6 ms | 530.5 MiB | 551.9 MiB | 40.5 ms |
| Tauri package payload | 696.6 ms | 458.8 MiB | 487.9 MiB | 43.4 ms |

## Supplemental Ubuntu payload benchmark

Ubuntu under WSL with WebKitWebDriver and Xvfb completed three Tauri-only trials against the extracted Debian payload. Node 24.16.0, x64, kernel 6.18.58.1-microsoft-standard-WSL2 and Intel Core i9-11950H.

| App | Cold prompt | Idle RSS | Sustained RSS | Loaded echo |
| --- | ---: | ---: | ---: | ---: |
| Tauri package payload | 1013.4 ms | 614.4 MiB | 635.6 MiB | 37.0 ms |

These results supplement native installed measurements and do not provide a same-host Electron comparison.

## Windows actual profile isolation

On the physical Windows machine, the Electron profile existed and its sessions document was present. No Tauri profile existed and no matching Electron Agentic Command process was running at the start of the check. Launching the extracted production payload initialized the default Tauri profile separately. The same three top-level Electron JSON files retained identical SHA-256 hashes after the Tauri process exited. No Electron file contents were read into the test output.

The native Windows folder picker and Monaco editor also passed an extracted-release check that opened a disposable folder, saved exact UTF-8 bytes, relaunched and reopened the file.

## Ubuntu actual profile isolation (WSL supplement)

The existing Electron sessions document was present, the Tauri data directory was absent, and no matching Electron process was active. Launching the extracted Debian payload created the separate default data directory. All three Electron top-level JSON files retained identical hashes. The native Ubuntu clean-host isolation check remains separate. The extracted Debian payload also passed the real GTK chooser, Monaco UTF-8 save, and reopen checks in a private X11 session with Openbox and AT-SPI.

## First hosted installed checks

The [0c894b8 hosted run](https://github.com/jvdub/agent-command/actions/runs/50348154693) installed the published Debian package on Ubuntu 24.04.5 LTS and passed launch, default-profile isolation against a seeded Electron fixture, three installed Tauri terminal trials, uninstall, and desktop-launcher removal. The Tauri profile remained after uninstall. The installed package SHA-256 was `8c511366de629d26caffbafad81e7518a65374ce46d99e9d0f7586c1189b00c9`.

| Installed Ubuntu Tauri | Cold prompt | Idle RSS | Sustained RSS | Loaded echo |
| --- | ---: | ---: | ---: | ---: |
| AMD EPYC 9V45, Node 22.23.5 | 1022.0 ms | 615.3 MiB | 628.9 MiB | 43.8 ms |

Windows Server 2025 build 26100 installed and launched the NSIS package twice and verified the default profile fixture. Its editor check stopped waiting for WebView2 debugging to initialize. Uninstall cleanup ran. A follow-up run adds launch diagnostics and a longer deadline, and orders the profile test after interactive checks.

## Physical Windows installed lifecycle

A regular, non-elevated Windows 11 Pro x64 account was checked for existing installer registration and launcher shortcuts before installing. The extracted package used for the earlier benchmark was rebuilt from the packaging branch before the installation test. The NSIS installer SHA-256 was `4d7e4eff4013d7529fda6682958fbc7721112d06b20229248d7e475dfae37e3b`.

The per-user installer ran with a unique temporary installation directory. The installed executable launched twice, the real folder picker and editor saved exact UTF-8 bytes and reopened the file after relaunch, and three installed terminal trials completed. The uninstaller removed the executable and registry entry; no Agentic Command shortcut remained. The separate Tauri profile was retained. The real Electron profile JSON files retained their earlier hashes.

| Installed Windows Tauri | Cold prompt | Idle working set | Sustained working set | Loaded echo |
| --- | ---: | ---: | ---: | ---: |
| Intel Core i9-11950H, Node 24.13.0 | 686.3 ms | 458.5 MiB | 486.7 MiB | 39.9 ms |

The original paired benchmark was also repeated against a temporary installed Windows build using three alternating Electron/Tauri trials. The same non-elevated account uninstalled the test package again.

| App | Cold prompt | Idle working set | Sustained working set | Loaded echo |
| --- | ---: | ---: | ---: | ---: |
| Electron reference | 764.3 ms | 526.9 MiB | 546.1 MiB | 43.9 ms |
| Installed Tauri | 698.7 ms | 454.6 MiB | 484.7 MiB | 33.3 ms |

## Hosted Ubuntu full installed verification

The [6a6000e hosted Ubuntu lifecycle](https://github.com/jvdub/agent-command/actions/runs/50349618211/job/155331594376) passed the full sequence, including the actual GTK folder chooser, editor save/reopen, terminal, default-profile fixture isolation, installed benchmark, and removal of both binary and launcher. The package SHA-256 was `0762561713739bf7081b29c8f3de3ebdcd70dbd8b190733a27f472f4346d3fa7`. Ubuntu 24.04.5 LTS, x64, kernel 7.0.0-1018-aws, Intel Xeon 6975P-C, Node 22.23.5.

| Installed Ubuntu Tauri | Cold prompt | Idle RSS | Sustained RSS | Loaded echo |
| --- | ---: | ---: | ---: | ---: |
| Three trials | 958.0 ms | 612.1 MiB | 628.1 MiB | 38.9 ms |

## Verification still open

Physical Windows and native hosted Ubuntu passed installed terminal, editor, relaunch and uninstall checks. Hosted Windows interactive checks remain open where the runner cannot expose WebView2 debugging; the lifecycle harness records this as an explicit partial hosted result only after the application proves it rendered. A clean Windows VM with a fresh OS image and a same-machine paired Electron installed benchmark on native Ubuntu remain unverified. The WSL comparison stopped before the first trial because the Electron reference installation was incomplete. The extracted Debian executable passed its launch check independently.
