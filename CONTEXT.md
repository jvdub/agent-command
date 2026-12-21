# Agentic Command

Agentic Command is a desktop wrapper for interactive command-line AI harnesses, including Codex, Claude Code and OpenCode. It provides multiple isolated terminal sessions, workspace browsing and editing, Git integration, and local profile persistence.

## Language

**CLI harness**

A separately installed interactive AI command-line application, launched in a session.

**Session**

A named terminal configured with an executable, arguments and a working directory. Named sessions persist across application restarts and can be restarted by the user.

**Manual terminal**

An auxiliary shell associated with a named running session. It shares the owner's launch directory and its lifetime is bounded by the owner's process.

**Workspace**

A folder selected by the user for browsing, editing and inspecting repository changes. Native access is scoped to the current folder selection.

**Git playbook**

A user-reviewed prompt sent to a running agent with permission to receive Git prompts from Agentic Command. The user selects the playbook and edits or confirms the prompt.

**Profile**

The local Tauri application data containing preferences, named session metadata, protected terminal history and diagnostic logs.

**Terminal replay**

The native service's bounded output history, used to reconcile the terminal view when switching sessions or reconnecting to a process.

Work Graph and Managed Runs are retired from this application at M5.3. Their original product specifications and implementation history remain available in Git for a future project.
