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
    find("#terminal-start").click();
    return waitFor(async () => {
      const record = (await invoke("terminal_list")).find((record) => record.label === label);
      return record?.isRunning && find("#native-status").textContent === "Running"
        && find("#terminal-sessions").value === String(record.id) && record;
    }, label);
  }

  async function writeProfile() {
    const { directory } = await invoke("terminal_defaults");
    const failure = await invoke("terminal_start", {
      request: { program: "missing-diagnostic-fixture-06ad7344", args: [], directory, cols: 80, rows: 24 },
      label: "Private diagnostic label",
    }).then(() => null, (error) => error);
    if (failure?.code !== "launchFailed") throw new Error("Expected a structured launch failure");
    const alpha = await create("Profile alpha");
    const windows = find("#terminal-program").value === "powershell.exe";
    await waitFor(() => screen().includes("profile-input-ready"), "profile input readiness");
    const input = windows ? "profile-fixture\r" : "profile-fixture\n";
    await invoke("terminal_input", { sessionId: alpha.processId, input });
    await waitFor(() => screen().includes(marker), "private terminal output");
    const beta = await create("Profile beta");
    await invoke("terminal_stop", { sessionId: beta.processId });
    const picker = find("#terminal-sessions");
    picker.value = String(alpha.id);
    picker.dispatchEvent(new Event("change"));
    await waitFor(async () => (await invoke("profile_get_preferences")).selectedSessionId === alpha.id,
      "persistent selection");
    const theme = find("#desktop-theme");
    theme.value = "dark";
    theme.dispatchEvent(new Event("change", { bubbles: true }));
    await waitFor(async () => !theme.disabled && (await invoke("profile_get_preferences")).theme === "dark",
      "persistent theme");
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
    if (find("#desktop-theme").value !== "dark" || document.documentElement.dataset.theme !== "dark") {
      throw new Error("Restored theme did not reach the renderer");
    }
    if (available) {
      const bytes = await invoke("profile_get_history", { sessionId: alpha.id });
      if (!new TextDecoder().decode(new Uint8Array(bytes)).includes(marker)) {
        throw new Error("Restored protected history did not contain the output marker");
      }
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
