// Injected only in a native-smoke app with an isolated profile.
(() => {
  const deadline = Date.now() + 20000;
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

  async function create(label) {
    const program = find("#terminal-program");
    if (program.value === "powershell.exe") {
      find("#terminal-args").value = JSON.stringify([
        "-NoLogo", "-NoProfile", "-NoExit", "-Command",
        "Remove-Module PSReadLine -ErrorAction SilentlyContinue",
      ]);
    } else {
      program.value = "/bin/sh";
      find("#terminal-args").value = '["-i"]';
    }
    find("#terminal-label").value = label;
    find("#terminal-start").click();
    return waitFor(async () => {
      const record = (await invoke("terminal_list")).find((record) => record.label === label);
      return record?.isRunning && find("#native-status").textContent === "Running"
        && find("#terminal-sessions").value === String(record.id) && record;
    }, label);
  }

  async function writeProfile() {
    const alpha = await create("Profile alpha");
    const windows = find("#terminal-program").value === "powershell.exe";
    const input = windows
      ? "[Console]::WriteLine('private-terminal-' + 'profile-fixture')\r\n"
      : "printf '%s%s\\n' private-terminal- profile-fixture\n";
    await invoke("terminal_input", { sessionId: alpha.processId, input });
    await waitFor(() => screen().includes(marker), "private terminal output");
    await create("Profile beta");
    const picker = find("#terminal-sessions");
    picker.value = String(alpha.id);
    picker.dispatchEvent(new Event("change"));
    await waitFor(async () => (await invoke("profile_get_preferences")).selectedSessionId === alpha.id,
      "persistent selection");
    await invoke("profile_set_theme", { theme: "dark" });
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
    if (available) {
      await waitFor(() => screen().includes(marker), "restored terminal output");
    } else if ((await invoke("profile_get_history", { sessionId: alpha.id })).length || screen().includes(marker)) {
      throw new Error("Terminal output was restored without protection");
    }
  }

  window.addEventListener("DOMContentLoaded", async () => {
    try {
      await waitFor(() => !find("#terminal-start").disabled, "terminal initialization");
      if (agenticProfileSmokePhase === "write") await writeProfile();
      else await restoreProfile(agenticProfileSmokePhase === "restore");
      await invoke("health", { diagnostic: "profile-smoke-ready" });
    } catch (error) {
      await invoke("health", { diagnostic: `profile-smoke-error: ${String(error)}` });
    }
  }, { once: true });
})();
