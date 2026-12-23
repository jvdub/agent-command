// This script is injected only by a native-smoke build with an isolated smoke profile.
(() => {
  const report = (diagnostic) => window.__TAURI_INTERNALS__.invoke("health", { diagnostic });
  const invoke = (command, args) => window.__TAURI_INTERNALS__.invoke(command, args);
  const element = (id) => document.querySelector("#" + id);
  const readRows = () => document.querySelector(".xterm-rows").textContent.replace(/\u00a0/g, " ");
  const originalMatchMedia = window.matchMedia.bind(window);
  const nativeScheme = originalMatchMedia("(prefers-color-scheme: dark)");
  const systemScheme = Object.assign(new EventTarget(), { matches: nativeScheme.matches });
  window.matchMedia = (query) => query === "(prefers-color-scheme: dark)" ? systemScheme : originalMatchMedia(query);

  async function waitFor(predicate, label) {
    const deadline = Date.now() + 12000;
    while (true) {
      if (predicate()) return;
      if (Date.now() >= deadline) throw new Error(`Timed out waiting for ${label}`);
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
  }

  function shortcut(target, key, modifiers = {}) {
    target.dispatchEvent(new KeyboardEvent("keydown", { key, ...modifiers, bubbles: true, cancelable: true }));
  }

  async function verifyPlaybooks(windows) {
    // A deterministic stand-in for an agent. Wait for explicit input, then
    // stage one edit, fail the commit and leave the other file untouched.
    const script = windows
      ? "[Console]::WriteLine('fixture-ready'); $null = [Console]::ReadLine(); git add src/hello.txt; git commit -m fixture -- absent.txt; if ($LASTEXITCODE) { [Console]::WriteLine('commit-failed') }"
      : "echo fixture-ready; read -r line; git add src/hello.txt; git commit -m fixture -- absent.txt || echo commit-failed";
    element("terminal-launcher").click();
    element("terminal-directory").value += (windows ? "\\" : "/") + "Workspace fixture";
    element("terminal-args").value = JSON.stringify(windows ? ["-NoProfile", "-Command", script] : ["-c", script]);
    element("terminal-agent").click();
    element("terminal-start").click();
    const ask = element("ask-agent-button");
    await waitFor(() => readRows().includes("fixture-ready") && !ask.disabled, "Git agent");
    element("files-tab").click();
    const prompt = element("git-playbook-prompt");
    const send = element("git-playbook-send");
    const choose = item => { ask.click(); item.click(); };
    const items = document.querySelectorAll("#ask-agent-menu button");
    if (items.length !== 7) throw new Error("Missing Git playbooks");
    for (const item of items) {
      choose(item);
      if (!prompt.value.includes("Workspace fixture")) throw new Error("Missing Git workspace");
      prompt.value = "unsent draft";
      element("git-playbook-close").click();
    }
    choose(items[0]);
    if (!prompt.value.includes("Keep this read-only")) throw new Error("Expected fresh review prompt");
    prompt.value = "x".repeat(17000);
    send.click();
    send.click();
    await waitFor(() => element("git-playbook-status").textContent.includes("Could not send"), "failed send");
    if (prompt.value.length !== 17000 || send.disabled) throw new Error("Lost failed prompt");
    prompt.value = "Run fixture";
    send.click();
    await waitFor(() => readRows().includes("commit-failed") && ask.disabled, "Git failure in terminal");
    element("workspace-refresh").click();
    const changes = () => Array.from(document.querySelectorAll(".modified-file"), item => item.textContent);
    await waitFor(() => changes().includes("A src/hello.txt") && changes().includes("??src/check.ts"), "preserved Git changes");
  }

  async function verifyWorkspace(windows) {
    const browser = element("workspace-browser");
    const tree = element("workspace-tree");
    await waitFor(() => !element("workspace-pick").disabled, "session workspace ready");
    element("files-tab").click();
    element("workspace-pick").click();
    await waitFor(() => element("workspace-name").textContent === "Workspace fixture" && tree.querySelector("summary")?.textContent === "src", "picked workspace directory");
    if (browser.hidden || element("workspace-name").textContent !== "Workspace fixture" ||
        tree.querySelector("summary").textContent !== "src" || tree.textContent.includes("node_modules")) {
      throw new Error("Workspace tree did not show the selected and filtered root");
    }
    tree.querySelector("summary").click();
    await waitFor(() => tree.textContent.includes("hello.txt"), "nested workspace file");
    const file = name => Array.from(tree.querySelectorAll("button")).find(button => button.textContent === name);
    const editor = element("workspace-editor");
    const message = () => editor.querySelector("[data-editor-message]")?.textContent;
    const closeEditor = () => editor.querySelector("[data-editor-close]").click();
    file("hello.txt").click();
    await waitFor(() => editor.querySelector(".view-lines")?.textContent.includes("Hello"), "Monaco text");
    editor.querySelector("textarea").focus();
    document.execCommand("insertText", false, "Ω");
    await waitFor(() => message() === "Unsaved changes", "editor input");
    const confirm = window.confirm;
    let prompted = false;
    window.confirm = () => { prompted = true; return false; };
    try {
      await report("editor-check-close");
      await waitFor(() => prompted, "unsaved draft confirmation");
      if (editor.hidden || message() !== "Unsaved changes") throw new Error("Cancelled close lost the draft");
    } finally {
      window.confirm = confirm;
    }
    editor.querySelector("[data-editor-save]").click();
    await waitFor(() => message() === "Saved", "editor save");
    closeEditor();
    element("workspace-refresh").click();
    const changed = () => Array.from(document.querySelectorAll(".modified-file")).find(item => item.textContent === "AMsrc/hello.txt");
    await waitFor(changed, "staged and unstaged file");
    changed().click();
    await waitFor(() => editor.querySelector(".view-lines")?.textContent.includes("ΩHello"), "saved Unicode");
    closeEditor();
    tree.querySelector("summary").click();
    await waitFor(() => file("check.ts"), "workspace refresh");
    file("check.ts").click();
    await waitFor(() => editor.querySelector(".squiggly-error"), "TypeScript worker diagnostic");
    closeEditor();
    element("workspace-refresh").click();
    await waitFor(() => tree.querySelector("summary") && !tree.textContent.includes("hello.txt"), "workspace reload");
    element("agent-tab").click();
    if (!element("files-panel").inert || element("agent-panel").inert) throw new Error("Agent tab did not hide the Files surface");
  }

  async function verifyDesktopControls(windows) {
    const launcher = element("terminal-launcher");
    const form = element("terminal-launch");
    const label = element("terminal-label");
    const menu = element("desktop-menu");
    menu.open = true;
    const menuLauncher = menu.querySelector('[data-desktop-action="openLauncher"]');
    menuLauncher.click();
    if (form.hidden || document.activeElement !== label) throw new Error("Menu launcher did not focus the form");
    shortcut(label, "Escape");
    if (!form.hidden || document.activeElement !== menu.querySelector("summary")) throw new Error("Launcher Escape did not restore menu focus");

    launcher.click();
    const terminal = () => document.querySelector("#terminal textarea");
    if (form.hidden) throw new Error("New session button did not open launcher");
    element("native-status").click();
    if (!form.hidden) throw new Error("Outside click did not dismiss launcher");
    terminal().focus();
    shortcut(terminal(), "N", { ctrlKey: true, shiftKey: true });
    if (form.hidden || document.activeElement !== label) throw new Error("Launcher keyboard route did not work");
    shortcut(label, "Escape");
    if (!form.hidden || document.activeElement !== terminal()) throw new Error("Launcher Escape did not restore terminal focus");
    const contextMenu = new MouseEvent("contextmenu", { clientX: 100, clientY: 100, bubbles: true, cancelable: true });
    terminal().dispatchEvent(contextMenu);
    if (!contextMenu.defaultPrevented || !menu.open) throw new Error("The terminal context menu did not open");
    shortcut(document.activeElement, "Escape");
    if (menu.open || document.activeElement !== terminal()) throw new Error("Closing the context menu did not restore terminal focus");

    const theme = element("desktop-theme");
    const viewport = () => getComputedStyle(document.querySelector("#terminal .xterm-scrollable-element")).backgroundColor;
    async function setTheme(value) {
      theme.value = value;
      theme.dispatchEvent(new Event("change", { bubbles: true }));
      await waitFor(() => !theme.disabled, "theme write");
    }
    await setTheme("light");
    if (document.documentElement.dataset.theme !== "light") throw new Error("Light theme did not apply");
    const lightTerminal = viewport();
    await setTheme("dark");
    if (document.documentElement.dataset.theme !== "dark" || viewport() === lightTerminal) {
      throw new Error("Dark theme did not update xterm and document");
    }
    if ((await invoke("profile_get_preferences")).theme !== "dark") throw new Error("Theme did not reach desktop profile");
    await setTheme("system");
    systemScheme.matches = false;
    systemScheme.dispatchEvent(new Event("change"));
    if (document.documentElement.dataset.theme !== "light") throw new Error("System light theme did not propagate");
    systemScheme.matches = true;
    systemScheme.dispatchEvent(new Event("change"));
    if (document.documentElement.dataset.theme !== "dark") throw new Error("System dark theme did not propagate");

    await invoke("desktop_open_url", { url: "https://example.test/terminal-guide" });
    for (const url of ["javascript:alert(1)", "file:///etc/passwd", "vscode://command/unapproved"]) {
      try {
        await invoke("desktop_open_url", { url });
        throw new Error("Disallowed terminal URL was accepted");
      } catch (error) {
        if (error.code !== "externalUrl") throw error;
      }
    }
    const page = location.href;
    const popup = window.open("about:blank", "_blank");
    location.href = "https://example.invalid/blocked";
    await new Promise((resolve) => setTimeout(resolve, 250));
    if (location.href !== page || (popup && !popup.closed)) throw new Error("WebView allowed navigation or a popup");

    launcher.click();
    const args = windows
      ? ["-NoProfile", "-Command", [
          "[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false)",
          "[Console]::InputEncoding=[System.Text.UTF8Encoding]::new($false)",
          "[Console]::TreatControlCAsInput=$true",
          "function Read-TerminalLine { $line = [System.Text.StringBuilder]::new(); while ($true) { $key = [Console]::ReadKey($true); if ($key.Key -eq [ConsoleKey]::Enter) { return $line.ToString() }; [void]$line.Append($key.KeyChar) } }",
          "[Console]::WriteLine('desktop-copy-4739')",
          "$first = Read-TerminalLine; $second = Read-TerminalLine",
          "[Console]::WriteLine($first + '|' + $second)",
          "if ([Console]::ReadKey($true).KeyChar -eq [char]3) { [Console]::WriteLine('desktop-interrupted'); exit 0 }; exit 12",
        ].join("; ")]
      : ["-c", "stty -echo -isig; printf '%s\\n' desktop-copy-4739; IFS= read -r a; IFS= read -r b; printf '%s|%s\\n' \"$a\" \"$b\"; stty -icanon min 1 time 0; key=$(dd bs=1 count=1 status=none | od -An -t u1); if [ \"$key\" -eq 3 ]; then printf '%s\\n' desktop-interrupted; else exit 12; fi"];
    element("terminal-args").value = JSON.stringify(args);
    element("terminal-start").click();
    await waitFor(() => readRows().includes("desktop-copy-4739"), "desktop clipboard fixture");
    const row = Array.from(document.querySelectorAll(".xterm-rows > div")).find((item) => item.textContent.includes("desktop-copy-4739"));
    terminal().focus();
    const bounds = row.getBoundingClientRect();
    const screen = document.querySelector("#terminal .xterm-screen");
    function selectRow(detail) {
      const event = { button: 0, clientX: bounds.left + 4, clientY: bounds.top + bounds.height / 2, detail, bubbles: true };
      screen.dispatchEvent(new MouseEvent("mousedown", event));
      screen.dispatchEvent(new MouseEvent("mouseup", event));
    }
    selectRow(3);
    shortcut(terminal(), "c", { ctrlKey: true });
    await waitFor(() => element("desktop-result").textContent === "Terminal selection copied", "terminal Ctrl+C copy")
      .catch((error) => { throw new Error(`${error.message} (${element("desktop-result").textContent})`); });
    if (!(await invoke("desktop_read_clipboard")).includes("desktop-copy-4739")) throw new Error("Ctrl+C did not copy the selected output");
    selectRow(1);

    const clipboard = "café 😀\n雪 second line\n";
    await invoke("desktop_write_clipboard", { text: clipboard });
    if ((await invoke("desktop_read_clipboard")).replace(/\r\n/g, "\n") !== clipboard) throw new Error("Native clipboard changed Unicode or line breaks");
    shortcut(terminal(), "v", { ctrlKey: true });
    await waitFor(() => readRows().includes("café 😀|雪 second line"), "Unicode pasted across the PTY")
      .catch((error) => { throw new Error(`${error.message} (${JSON.stringify(readRows().trim().slice(-300))})`); });
    shortcut(terminal(), "f", { ctrlKey: true });
    const query = element("terminal-query");
    if (document.activeElement !== query) throw new Error("Terminal Find did not focus its field");
    shortcut(query, "Escape");
    if (!element("terminal-find").hidden || document.activeElement !== terminal()) throw new Error("Escape did not dismiss Find");
    shortcut(terminal(), "c", { ctrlKey: true });
    await waitFor(() => readRows().includes("desktop-interrupted"), "unselected Ctrl+C reached the PTY");
    await waitFor(() => element("native-status").textContent === "Exited with code 0", "desktop clipboard fixture exit");
  }

  async function verifySessions(windows) {
    const picker = element("terminal-sessions");
    const start = element("terminal-start");
    const status = element("native-status");

    async function launch(label, marker) {
      const args = windows
        ? ["-NoProfile", "-Command", `[Console]::WriteLine('${marker}'); $null = Read-Host 'continue'; [Console]::WriteLine('ack-${marker}'); $null = Read-Host 'finish'`]
        : ["-c", `printf '%s\\n' '${marker}'; read -r value; printf '%s\\n' 'ack-${marker}'; read -r value`];
      await waitFor(() => !start.disabled, "launch available");
      element("terminal-launcher").click();
      element("terminal-label").value = label;
      element("terminal-args").value = JSON.stringify(args);
      start.click();
      await waitFor(() => readRows().includes(marker), marker);
      return (await invoke("terminal_list")).find((item) => item.label === label);
    }

    async function select(id, marker) {
      await waitFor(() => !picker.disabled, "selection available");
      const row = document.querySelector(`.session-row[data-id="${id}"]`);
      if (!row || row.disabled) throw new Error("Session row is unavailable");
      row.click();
      await waitFor(() => readRows().includes(marker), "replayed " + marker);
      await waitFor(() => document.querySelector(`.session-row[data-id="${id}"]`)?.getAttribute("aria-current") === "true", "selected session row");
      if (readRows().split(marker).length !== 2) throw new Error("Duplicate replay for " + marker);
    }

    const alpha = await launch("Alpha", "name-alpha-7163");
    const bravo = await launch("Bravo", "name-bravo-8452");
    element("terminal-launcher").click();
    await select(alpha.id, "name-alpha-7163");
    if (!element("terminal-launch").hidden) throw new Error("Launcher prevented the first terminal selection");
    await select(bravo.id, "name-bravo-8452");
    const manualButton = element("terminal-manual");
    manualButton.click();
    await waitFor(() => !manualButton.disabled && picker.value !== String(bravo.id), "manual terminal launch");
    const manual = (await invoke("terminal_list")).find((item) => item.id === Number(picker.value));
    if (manual.ownerId !== bravo.id) throw new Error("Manual terminal used the wrong owner");

    const command = windows ? "Write-Output ('manual-' + '9291')\r" : "printf '%s%s\\n' manual- 9291\n";
    await invoke("terminal_input", { sessionId: manual.processId, input: command });
    await waitFor(() => readRows().includes("manual-9291"), "manual terminal output");

    await invoke("terminal_input", { sessionId: bravo.processId, input: windows ? "\r" : "\n" });
    await select(bravo.id, "ack-name-bravo-8452");
    if (readRows().includes("manual-9291") || readRows().includes("name-alpha-7163")) throw new Error("Terminal output crossed sessions");
    await select(manual.id, "manual-9291");
    await select(alpha.id, "name-alpha-7163");
    // Switch twice without waiting for outstanding reads to exercise A → B → A.
    for (const id of [bravo.id, alpha.id]) {
      picker.value = String(id);
      picker.dispatchEvent(new Event("change"));
    }
    await invoke("terminal_input", { sessionId: alpha.processId, input: windows ? "\r" : "\n" });
    await waitFor(() => readRows().includes("ack-name-alpha-7163"), "current stream after rapid switching");
    element("terminal-restart").click();
    await waitFor(() => !picker.disabled && readRows().includes("name-alpha-7163"), "restarted Alpha output");
    const restarted = (await invoke("terminal_list")).find((item) => item.id === alpha.id);
    if (restarted.processId === alpha.processId) throw new Error("Restart retained the old process ID");

    element("terminal-stop").click();
    await waitFor(() => !picker.disabled && status.textContent === "Stopped", "stopped Alpha");
    const sessions = await invoke("terminal_list");
    if (!sessions.find((item) => item.id === bravo.id)?.isRunning || !sessions.find((item) => item.id === manual.id)?.isRunning) {
      throw new Error("Stopping Alpha stopped a different terminal");
    }
    await select(manual.id, "manual-9291");
    element("terminal-close").click();
    await waitFor(() => !picker.disabled && !Array.from(picker.options).some((option) => option.value === String(manual.id)), "closed manual terminal");

    await select(bravo.id, "ack-name-bravo-8452");
    manualButton.click();
    await waitFor(() => !manualButton.disabled && picker.value !== String(bravo.id), "second manual terminal");
    const retiredId = Number(picker.value);
    await select(alpha.id, "name-alpha-7163");
    const enter = windows ? "\r" : "\n";
    await invoke("terminal_input", { sessionId: bravo.processId, input: enter });

    async function waitForNativeExit(id) {
      const deadline = Date.now() + 10000;
      while (Date.now() < deadline) {
        if ((await invoke("terminal_list")).some((record) => record.id === id && record.exitCode === 0)) return;
        await new Promise((resolve) => setTimeout(resolve, 25));
      }
      throw new Error("Background terminal did not exit");
    }

    await waitForNativeExit(bravo.id);
    if (!Array.from(picker.options).some((option) => Number(option.value) === retiredId)) throw new Error("Expected a stale manual choice to exercise refresh");
    picker.value = String(retiredId);
    picker.dispatchEvent(new Event("change"));
    await waitFor(() => picker.value === String(bravo.id) && status.textContent === "Exited with code 0", "retired manual falls back to its exited owner");
    if (Array.from(picker.options).some((option) => Number(option.value) === retiredId)) throw new Error("Retired manual remained in the picker");

    const charlie = await launch("Charlie", "background-charlie-3248");
    await select(alpha.id, "name-alpha-7163");
    await invoke("terminal_input", { sessionId: charlie.processId, input: enter.repeat(2) });
    await waitForNativeExit(charlie.id);
    picker.value = String(charlie.id);
    picker.dispatchEvent(new Event("change"));
    await waitFor(() => status.textContent === "Exited with code 0" && element("terminal-stop").disabled
      && readRows().includes("ack-background-charlie-3248"), "selecting an exited background terminal");
  }

  window.addEventListener("DOMContentLoaded", async () => {
    try {
      const status = document.querySelector("#native-status");
      await waitFor(() => status.textContent === "Desktop host ready", "terminal initialization");
      const harness = element("terminal-harness");
      harness.value = "";
      harness.dispatchEvent(new Event("change"));
      const windows = element("terminal-program").value === "powershell.exe";
      await verifyDesktopControls(windows);
      element("terminal-launcher").click();

      const program = document.querySelector("#terminal-program");
      if (!windows) program.value = "/bin/sh";
      const args = windows
        ? [
            "-NoProfile",
            "-Command",
            "[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); " +
              "[Console]::WriteLine('frame ' + [char]::ConvertFromUtf32(128512)); " +
              "1..3 | ForEach-Object { [Console]::WriteLine('numbered-' + $_) }; exit 29",
          ]
        : [
            "-c",
            "printf 'frame \\360\\237'; sleep 0.1; printf '\\230\\200\\n'; " +
              "printf '%s\\n' numbered-1 numbered-2 numbered-3; exit 29",
          ];
      document.querySelector("#terminal-args").value = JSON.stringify(args);
      document.querySelector("#terminal-start").click();
      await waitFor(() => status.textContent === "Exited with code 29", "shell exit");
      try {
        await waitFor(() => {
          const rows = readRows();
          return rows.includes("frame 😀") && /numbered-1\s*numbered-2\s*numbered-3/.test(rows);
        }, "Unicode and ordered markers in xterm");
      } catch (error) {
        throw new Error(`${error.message}: ${JSON.stringify(readRows().slice(0, 200))}`);
      }
      await verifySessions(windows);
      await verifyWorkspace(windows);
      await verifyPlaybooks(windows);
      await report("terminal-stream-ready");
    } catch (error) {
      await report(`terminal-stream-error: ${String(error)}`);
    }
  }, { once: true });
})();
