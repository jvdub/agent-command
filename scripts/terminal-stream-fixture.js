// This script is injected only by a native-smoke build with an isolated smoke profile.
(() => {
  const report = (diagnostic) => window.__TAURI_INTERNALS__.invoke("health", { diagnostic });
  const invoke = (command, args) => window.__TAURI_INTERNALS__.invoke(command, args);
  const element = (id) => document.querySelector("#" + id);
  const readRows = () => document.querySelector(".xterm-rows").textContent.replace(/\u00a0/g, " ");

  async function waitFor(predicate, label) {
    const deadline = Date.now() + 12000;
    while (Date.now() < deadline) {
      if (predicate()) return;
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    throw new Error(`Timed out waiting for ${label}`);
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
      element("terminal-label").value = label;
      element("terminal-args").value = JSON.stringify(args);
      start.click();
      await waitFor(() => readRows().includes(marker), marker);
      return (await invoke("terminal_list")).find((item) => item.label === label);
    }

    async function select(id, marker) {
      await waitFor(() => !picker.disabled, "selection available");
      picker.value = String(id);
      picker.dispatchEvent(new Event("change"));
      await waitFor(() => readRows().includes(marker), "replayed " + marker);
      if (readRows().split(marker).length !== 2) throw new Error("Duplicate replay for " + marker);
    }

    const alpha = await launch("Alpha", "name-alpha-7163");
    const bravo = await launch("Bravo", "name-bravo-8452");
    await select(alpha.id, "name-alpha-7163");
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

      const program = document.querySelector("#terminal-program");
      const windows = program.value === "powershell.exe";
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
      await report("terminal-stream-ready");
    } catch (error) {
      await report(`terminal-stream-error: ${String(error)}`);
    }
  }, { once: true });
})();
