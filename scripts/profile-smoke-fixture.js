// Injected only in a native-smoke app with an isolated profile.
(() => {
  const deadline = Date.now() + 60000;
  const invoke = (...args) => window.__TAURI_INTERNALS__.invoke(...args);
  const marker = "private-terminal-profile-fixture";
  const find = (selector) => document.querySelector(selector);

  async function waitFor(predicate, label) {
    while (Date.now() < deadline) {
      const value = await predicate();
      if (value) return value;
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    throw new Error(`Timed out waiting for ${label}`);
  }

  function screen() {
    return find(".xterm-rows").textContent;
  }

  async function create(label, directory) {
    find("#terminal-launcher").click();
    const program = find("#terminal-program");
    // Keep the child alive at a stable prompt. Interactive shell startup and
    // line-editor redraws can repaint the marker after the initial assertion.
    const windows = program.value === "powershell.exe";
    if (!windows) program.value = "/bin/sh";
    const args = windows
      ? ["-NoLogo", "-NoProfile", "-Command", [
          "[Console]::WriteLine('profile-input-ready')",
          "$line = [Console]::ReadLine()",
          "[Console]::WriteLine('private-terminal-' + $line)",
          "[void][Console]::ReadLine()",
        ].join("; ")]
      : ["-c", "printf 'profile-input-ready\\n'; IFS= read -r line; printf 'private-terminal-%s\\n' \"$line\"; IFS= read -r hold"];
    find("#terminal-args").value = JSON.stringify(args);
    find("#terminal-label").value = label;
    if (directory) find("#terminal-directory").value = directory;
    find("#terminal-start").click();
    return waitFor(async () => {
      const record = (await invoke("terminal_list")).find((record) => record.label === label);
      return record?.isRunning && find("#native-status").textContent === "Running"
        && find("#terminal-sessions").value === String(record.id) && record;
    }, label);
  }

  async function checkHarnesses() {
    const defaults = await invoke("terminal_defaults");
    const harness = find("#terminal-harness");
    const program = find("#terminal-program");
    const expectedNames = ["codex", "claude", "opencode"];
    if (defaults.harnesses.map(({ name }) => name).join(",") !== expectedNames.join(",")) {
      throw new Error("Missing known CLI harnesses");
    }
    for (const { name, program } of defaults.harnesses) {
      if (!program?.includes("CLI fixtures") || ![...harness.options].some((option) => option.value === name && option.dataset.program === program && !option.disabled)) {
        throw new Error("CLI discovery failed for " + name);
      }
    }
    for (const cli of defaults.harnesses) {
      find("#terminal-launcher").click();
      const card = Array.from(document.querySelectorAll(".harness-card")).find((card) => card.dataset.program === cli.program);
      if (!card || card.disabled) throw new Error("Missing available harness card");
      card.click();
      if (program.value !== cli.program || harness.value !== cli.name || find("#terminal-agent").checked) {
        throw new Error("CLI launcher did not select the executable or granted Git prompt access without consent");
      }
      if (card.getAttribute("aria-pressed") !== "true") throw new Error("Selected harness card was not reflected");
      find("#terminal-label").value = "Fixture harness";
      find("#terminal-start").click();
      await waitFor(() => screen().includes("CLI-HARNESS-READY-" + cli.name), "CLI harness output");
      find("#terminal-close").click();
      await waitFor(async () => !(await invoke("terminal_list")).some((record) => record.label === "Fixture harness"),
        "closed CLI harness");
      await waitFor(() => !find("#terminal-start").disabled, "launcher ready after harness close");
    }
    harness.value = "";
    harness.dispatchEvent(new Event("change", { bubbles: true }));
    if (program.value !== defaults.program) throw new Error("Custom command did not restore shell");
  }

  async function menu(action) {
    await invoke("health", { diagnostic: `profile-smoke-menu:app-${action}` });
  }

  async function writeProfile() {
    await checkHarnesses();
    const { directory } = await invoke("terminal_defaults");
    const failure = await invoke("terminal_start", {
      request: { program: "missing-diagnostic-fixture-06ad7344", args: [], directory, cols: 80, rows: 24 },
      label: "Private diagnostic label",
    }).then(() => null, (error) => error);
    if (failure?.code !== "launchFailed") throw new Error("Expected a structured launch failure");
    const windows = find("#terminal-program").value === "powershell.exe";
    const separator = windows ? "\\" : "/";
    const alpha = await create("Profile alpha", directory + separator + "Explorer alpha");
    await waitFor(() => find("#workspace-name").textContent === "Explorer alpha" && find("#workspace-tree").textContent.includes("alpha.txt"), "automatic first workspace");
    await waitFor(() => screen().includes("profile-input-ready"), "profile input readiness");
    const input = windows ? "profile-fixture\r" : "profile-fixture\n";
    find("#files-tab").click();
    await invoke("terminal_input", { sessionId: alpha.processId, input });
    await waitFor(() => screen().includes(marker), "private terminal output");
    if (find("#files-panel").inert) throw new Error("Background terminal output changed the active tab");
    find("#agent-tab").click();
    const beta = await create("Profile beta", directory + separator + "Explorer beta");
    await waitFor(() => find("#workspace-name").textContent === "Explorer beta" && find("#workspace-tree").textContent.includes("beta.txt"), "automatic second workspace");
    if (find("#workspace-tree").textContent.includes("alpha.txt")) throw new Error("Workspace selection leaked across sessions");
    await waitFor(() => screen().includes("profile-input-ready"), "second session readiness");
    const simultaneous = await invoke("terminal_list");
    if (simultaneous.filter((record) => record.isRunning).length !== 2 || screen().includes(marker)) {
      throw new Error("Concurrent sessions did not remain isolated");
    }
    await invoke("terminal_stop", { sessionId: beta.processId });
    const picker = find("#terminal-sessions");
    picker.value = String(alpha.id);
    picker.dispatchEvent(new Event("change"));
    await waitFor(async () => (await invoke("profile_get_preferences")).selectedSessionId === alpha.id,
      "persistent selection");
    await waitFor(() => screen().includes(marker) && find("#native-status").textContent === "Running",
      "resumed first terminal replay");
    await waitFor(() => find("#workspace-name").textContent === "Explorer alpha" && find("#workspace-tree").textContent.includes("alpha.txt"), "automatic workspace on switch");
    if (find("#agent-tab").getAttribute("aria-selected") !== "true" || !find("#files-panel").inert) throw new Error("Selecting session did not open Agent tab");
    const terminalWidth = find("#terminal").getBoundingClientRect().width;
    find("#files-tab").click();
    if (!find("#agent-panel").inert || find("#files-panel").inert || find("#terminal").getBoundingClientRect().width !== terminalWidth) throw new Error("Files tab changed the terminal layout");
    const file = find('#workspace-tree .tree-file');
    file.click();
    await waitFor(() => find("#workspace-editor .view-lines")?.textContent.replace(/\u00a0/g, " ").includes("alpha file"), "file viewer content");
    await waitFor(() => file.getAttribute("aria-current") === "true", "selected file row");
    const editor = find("#workspace-editor");
    editor.querySelector("textarea").focus();
    document.execCommand("insertText", false, "draft ");
    await waitFor(() => editor.querySelector("[data-editor-message]").textContent === "Unsaved changes", "unsaved file");
    find("#agent-tab").click();
    if (find("#agent-panel").inert || !find("#files-panel").inert || !screen().includes(marker)) throw new Error("Agent tab lost terminal output");
    find("#files-tab").click();
    if (editor.hidden || editor.querySelector("[data-editor-message]").textContent !== "Unsaved changes") throw new Error("Files tab lost the draft");
    const confirm = window.confirm;
    let prompted = false;
    window.confirm = () => { prompted = true; return false; };
    try {
      await menu("close");
      await waitFor(() => prompted && !editor.hidden, "File Close respects the unsaved draft");
      prompted = false;
      find(`.session-row[data-id="${beta.id}"]`).click();
      if (!prompted || picker.value !== String(alpha.id) || editor.hidden) throw new Error("Cancelled workspace change lost the active file or session");
    } finally { window.confirm = confirm; }
    editor.querySelector("[data-editor-save]").click();
    await waitFor(() => editor.querySelector("[data-editor-message]").textContent === "Saved", "save preserved draft");
    editor.querySelector("[data-editor-close]").click();
    await menu("preferences");
    await waitFor(() => find("#app-preferences").open, "File Preferences");
    const theme = find("#desktop-theme");
    theme.value = "dark";
    theme.dispatchEvent(new Event("change", { bubbles: true }));
    await waitFor(async () => !theme.disabled && (await invoke("profile_get_preferences")).theme === "dark",
      "persistent theme");
    find("#app-preferences").close();
    const codex = (await invoke("terminal_defaults")).harnesses.find(cli => cli.name === "codex");
    await invoke("desktop_set_harness_override", { harness: "codex", path: codex.program });
  }

  async function restoreProfile(available) {
    const records = await invoke("terminal_list");
    const alpha = records.find((record) => record.label === "Profile alpha");
    if (!alpha || records.length !== 2 || records.some((record) => record.isRunning || record.processId !== null)) {
      throw new Error("Expected two restored sessions with no running process");
    }
    const preferences = await invoke("profile_get_preferences");
    if (preferences.selectedSessionId !== alpha.id || preferences.theme !== "dark") {
      throw new Error(`The selected session or theme preference was not restored: ${JSON.stringify(preferences)}`);
    }
    await waitFor(() => find("#terminal-sessions").value === String(alpha.id)
      && find("#native-status").textContent === "Stopped", "selected stopped session");
    await waitFor(() => find("#workspace-name").textContent === "Explorer alpha" && find("#workspace-tree").textContent.includes("alpha.txt"), "restored session workspace");
    if (find("#desktop-theme").value !== "dark" || document.documentElement.dataset.theme !== "dark") {
      throw new Error("Restored theme did not reach the renderer");
    }
    await menu("settings");
    await waitFor(() => find("#app-settings").open && find("#settings-harnesses").textContent.includes("Custom launcher"), "persisted launcher in File Settings");
    find('#settings-harnesses button[aria-label="Reset Codex to auto-detect"]').click();
    await waitFor(() => find("#settings-status").textContent === "Auto-detect restored.", "reset Codex launcher");
    find("#app-settings").close();
    if (available) {
      const bytes = await invoke("profile_get_history", { sessionId: alpha.id });
      if (!new TextDecoder().decode(new Uint8Array(bytes)).includes(marker)) {
        throw new Error("Restored protected history did not contain the output marker");
      }
      await waitFor(() => screen().includes(marker), "restored terminal output");
    } else if ((await invoke("profile_get_history", { sessionId: alpha.id })).length || screen().includes(marker)) {
      throw new Error("Terminal output was restored without protection");
    }
    find("#terminal-restart").click();
    await waitFor(async () => (await invoke("terminal_list")).some((record) => record.id === alpha.id && record.isRunning),
      "restarted restored session");
    await waitFor(() => screen().includes("profile-input-ready") && find("#native-status").textContent === "Running",
      "restarted terminal output");
    find("#terminal-stop").click();
    await waitFor(async () => (await invoke("terminal_list")).every((record) => !record.isRunning),
      "stopped restored session");
    if (navigator.userAgent.includes("Windows")) {
      const beta = records.find((record) => record.label === "Profile beta");
      // The stop IPC can finish before the renderer completes its record refresh.
      const row = await waitFor(() => {
        const candidate = find(`.session-row[data-id="${beta.id}"]`);
        return candidate && !candidate.disabled && !find("#terminal-restart").disabled && candidate;
      }, "stopped session controls ready");
      row.click();
      await waitFor(() => find("#terminal-sessions").value === String(beta.id) && !find("#terminal-restart").disabled, "stale Codex session selection");
      find("#terminal-restart").click();
      await waitFor(async () => (await invoke("terminal_list")).some((record) => record.id === beta.id && record.isRunning), "stale Codex session restarted");
      await waitFor(() => screen().includes("CLI-HARNESS-READY-codex") && screen().includes("CLI-HARNESS-ARGS-"), "replacement Codex output");
      if (!screen().includes("resume") || !screen().includes("--last")) throw new Error("Restart lost saved Codex arguments");
      find("#terminal-stop").click();
      await waitFor(async () => (await invoke("terminal_list")).every((record) => !record.isRunning), "stopped stale Codex session");
    }
  }

  window.addEventListener("DOMContentLoaded", async () => {
    try {
      await waitFor(() => !find("#terminal-start").disabled, "terminal initialization");
      if (agenticProfileSmokePhase === "write") await writeProfile();
      else await restoreProfile(agenticProfileSmokePhase === "restore");
      await invoke("health", { diagnostic: "profile-smoke-ready" });
    } catch (error) {
      await invoke("health", { diagnostic: `profile-smoke-error: ${error instanceof Error ? error.message : JSON.stringify(error)}` });
    }
  }, { once: true });
})();
