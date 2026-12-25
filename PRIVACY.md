# Privacy

Agentic Command is a local desktop application. It does not include telemetry,
analytics, advertising, or an Agentic Command cloud service.

## Data stored locally

Tauri uses the operating system's per-user application-data directory. The
default locations are:

- Windows — %APPDATA%/com.jvdub.agentic-command.tauri
- Ubuntu — ${XDG_DATA_HOME:-$HOME/.local/share}/com.jvdub.agentic-command.tauri

The Electron implementation uses its own profile. Tauri initializes a separate
profile without migrating or reading Electron session data.

Tauri stores session metadata and preferences in versioned local JSON documents. These can contain
working directory paths and launch arguments. Treat these values as ordinary
local metadata. Diagnostic logs record timestamps, event names, session IDs,
exit codes and error categories. The app retains up to two diagnostic logs
of 1 MiB each.

If you save a LiteLLM connection, Windows Credential Manager or the Linux
Secret Service stores its endpoint and key under your OS user account. Saved
sessions may include the gateway URL and selected model. The app fetches the
model list from the configured endpoint and passes the key into the connected
Codex process environment. Programs that Codex launches may inherit it. Use
**File → Settings → Remove key** to clear the credential from the OS store.

Terminal history uses Windows DPAPI or an unlocked Linux
Secret Service collection. When protection is unavailable, newly captured
terminal output is omitted from disk and existing encrypted history can be
retained for surviving sessions. Retained-history limits may omit additional
history. Workspace files and Git objects remain ordinary local repository data.

The application profile can be inspected in the listed data directory. Closing a
session removes it from the saved session list and discards its retained history.
Uninstalling the tested Tauri packages preserved the separate profile.

## Clipboard and external activity

Clipboard actions operate on terminal selections and input. Agent CLIs and shell
commands launched inside Agentic Command may
access networks or external services according to their own configuration and
privacy policies.

Agentic Command opens web links only when the user activates them. It does not
send diagnostics or session content automatically.
