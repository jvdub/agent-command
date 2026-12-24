# Tauri Release Readiness Checklist

The release targets are Windows 11 x64 (per-user NSIS installer) and Ubuntu
24.04 LTS amd64 (Debian package). See the
[installed release verification record](research/tauri-release-verification.md)
for tested OS builds, installer hashes, results and remaining checks.

## Versioning

- Use semantic versioning.
- Keep pre-1.0 releases in the 0.x line while workflows may still change.
- Align the version in package.json, src-tauri/Cargo.toml, Tauri configuration,
  release notes and packaged artifacts.
- After updating the versions and merging to main, create and push a matching
  tag (for example, `git tag v0.1.0` followed by `git push origin v0.1.0`).
  The [release workflow](../.github/workflows/release.yml) checks the versions,
  runs the native host and installed lifecycle matrix, signs and retests the
  Windows package, and publishes both installers and SHA-256 checksums after
  all checks pass.

## Windows release signing setup

1. Create an Azure Artifact Signing account with a validated **Public Trust**
   certificate profile. Give the release identity the **Artifact Signing
   Certificate Profile Signer** role scoped to that profile. See the
   [Azure setup guide](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart).
2. Create the `windows-release-signing` GitHub environment and allow deployments
   from release tags matching `v*` only. Restrict creation and movement of
   release tags to maintainers. Configure Azure workload identity federation
   for that environment with the repository's GitHub OIDC subject and audience
   `api://AzureADTokenExchange`. See the
   [GitHub OIDC guide](https://docs.github.com/en/actions/how-tos/secure-your-work/security-harden-deployments/oidc-in-azure).
3. Set these environment variables in GitHub Actions. Azure OIDC supplies the
   job's short-lived credentials.

   | Variable | Value |
   | --- | --- |
   | `AZURE_CLIENT_ID` | Federated identity's application ID |
   | `AZURE_TENANT_ID` | Azure tenant ID |
   | `AZURE_SUBSCRIPTION_ID` | Subscription containing the signing profile |
   | `AZURE_SIGNING_ENDPOINT` | Artifact Signing endpoint for the account's region |
   | `AZURE_SIGNING_ACCOUNT` | Artifact Signing account name |
   | `AZURE_SIGNING_PROFILE` | Public Trust certificate profile name |
   | `WINDOWS_SIGNER_SUBJECT` | Full Windows-formatted subject distinguished name for the publisher |

The v0.1.3 tag has an explicit unsigned Windows exception. It publishes the
NSIS artifact from the same successful native host and installer lifecycle run,
and labels it unsigned in the release notes and download list.

For other tags, the release job signs the executable from the tested NSIS artifact, rebundles
it byte-for-byte, and signs the installer. Publishing requires valid timestamped
Authenticode signatures from the configured publisher on both files and a
successful install, relaunch, and uninstall of the signed installer.

## Automated gates

Run the native host CI matrix on Windows and Ubuntu. Verify dependency install,
Rust formatting, strict Clippy, Rust unit tests, TypeScript checks, generated IPC
binding drift, mock IPC renderer tests, native terminal and profile smoke tests,
and clean release package payloads. Verify concurrent terminal sessions, workspace editing and Git integration with deterministic fixtures. Review any explicit skipped or partial checks.

Build the production packages on their native hosts without smoke features:

- Windows — npm run tauri:package -- --bundles nsis
- Ubuntu — npm run tauri:package -- --bundles deb

Audit the Rust and JavaScript dependency resolutions before deciding release
readiness.

## Installed Windows and Ubuntu

- Install as documented from the same successful native host run on fresh OS
  images without Node.js or a development checkout. Use Windows WebView2 and
  Ubuntu WebKitGTK 4.1/GTK 3. Verify Git and desktop keyring availability.
- Launch from the Windows Start menu or Linux application launcher as a regular
  user. Verify restoring the window on second launch.
- Test CLI command discovery, an unavailable CLI, interactive prompts and
  errors. Run a live Codex launch on the Windows test machine. Record Claude Code and OpenCode availability, with absent installations expected on that machine.
- Start, stop, restart, remove and switch between sessions. Verify terminal
  input, Unicode streaming, manual terminal ownership and process cleanup.
- Exercise working directories with spaces, Unicode and long paths.
- Verify quick-open, modified files, editing and saving with exact UTF-8
  content and saved file reopen after app relaunch.
- Exercise Git status and playbooks in a disposable repository with staged, unstaged and untracked changes.
- Confirm terminal history survives relaunch without plaintext on disk when
  protected storage is available. Exercise DPAPI on Windows and Secret Service
  on Linux. Confirm new output is omitted from disk when protection is unavailable.
- Confirm profile isolation and unchanged hashes of existing Electron data.
- Close a stopped session and confirm its saved terminal history is removed.
- Inspect bounded local diagnostics in the documented profile directory.
- Test light, dark, system theme, keyboard shortcuts and 125%/150% DPI.
- Test long-running output, large workspaces, offline startup and CLI failure.
- On Windows, rerun security-sensitive lifecycle checks with Defender enabled.
- On Ubuntu, verify executable permissions, desktop-session PATH, and X11
  and Wayland where available.
- Repeat and record installed terminal performance measurements.

## Release artifact

- Verify product name, publisher, version, icons, application ID
  (com.jvdub.agentic-command.tauri) and selected native bundle formats.
- Inspect each package payload and confirm the release executable launches.
- Generate a complete third-party license and notice report.
- Verify platform signing and release distribution requirements.
- Exercise fresh install and uninstall paths. Record whether
  profile data remains and verify launcher and binary removal.
- Publish package checksums, release notes, privacy information and support
  guidance once release gates pass.
