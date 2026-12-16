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
    throw new Error(`Timed out waiting for ${label} ${find("#graph-error")?.textContent || ""}`);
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
    const beta = await create("Profile beta", agenticShapeRepository);
    await waitFor(() => screen().includes("profile-input-ready"), "linked session readiness");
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

  async function checkSessionLink(write) {
    const beta = (await invoke("terminal_list")).find((record) => record.label === "Profile beta");
    const ready = () => find("#graph-dialog").open && !find("#work-graph-view").hasAttribute("aria-busy");
    const link = (state) => waitFor(() => ready() &&
      find(`.work-graph-linked-session[data-session-id="${beta.id}"][data-state="${state}"]`), state + " graph link");
    if (write) {
      const picker = await waitFor(() => ready() && find("#graph-session-picker"), "graph session picker");
      picker.value = String(beta.id);
      picker.dispatchEvent(new Event("change", { bubbles: true }));
      find("#graph-link-session").click();
    }
    const stopped = await link("stopped");
    if (write) return;
    const selected = () => !find("#graph-dialog").open && !find("#terminal-sessions").disabled &&
      find("#terminal-sessions").value === String(beta.id);
    stopped.click();
    await waitFor(() => selected() && find("#native-status").textContent === "Stopped", "open restored session");
    find("#terminal-restart").click();
    await waitFor(async () => selected() && (await invoke("terminal_list")).some(
      (record) => record.id === beta.id && record.sessionKey === beta.sessionKey && record.isRunning
    ), "restart linked session");
    find("#work-graph-switch").click();
    (await link("running")).click();
    await waitFor(() => selected() && find("#native-status").textContent === "Running", "open running session");
    find("#terminal-close").click();
    await waitFor(async () => !find("#terminal-sessions").disabled &&
      !(await invoke("terminal_list")).some((record) => record.id === beta.id), "close linked session");
    await create("Profile beta");
    find("#work-graph-switch").click();
    await waitFor(() => ready() && find('.work-graph-linked-session[data-state="missing"]:disabled')
      && !find(".work-graph-linked-session[data-session-id]"), "missing session after same-label replacement");
  }
  async function checkGraph(write) {
    const ready = () => !find("#work-graph-view").hasAttribute("aria-busy");
    find("#work-graph-switch").click();
    if (write) {
      await waitFor(() => ready() && find("#initiative-title-input")?.getClientRects().length, "graph form");
      find("#initiative-title-input").value = "Reduce setup abandonment";
      find("#initiative-outcome-input").value = "Teams complete setup";
      find("#initiative-form").requestSubmit();
      const action = await waitFor(() => ready() && find('[data-work-action="explore.add-evidence"]'), "evidence action");
      find("[data-work-action-title]").value = "Setup interviews";
      action.click();
      await waitFor(() => ready() && find("#work-graph-canvas").textContent.includes("Setup interviews"), "added evidence");
      find("[data-work-risk-level]").value = "high";
      find("[data-work-risk-dimension]").value = "value";
      find("[data-work-action-summary]").value = "Unclear permissions";
      find('[data-work-action="explore.record-risk"]').click();
      await waitFor(() => ready() && find("#work-graph-attention-list").textContent.includes("High value risk"), "risk assessment");
      find("[data-work-action-title]").value = "Guided setup";
      find("[data-work-action-summary]").value = "Explain permissions";
      find("[data-work-target-customer]").value = "New teams";
      find("[data-work-success-measures]").value = "Fewer support calls";
      find("[data-work-accepted-uncertainty]").value = "Provider differences";
      find('[data-work-action="explore.form-bet"]').click();
      await waitFor(() => ready() && find("#work-graph-canvas").textContent.includes("Guided setup"), "product bet");
      find('#work-graph-canvas [data-work-node-id="initiative-1-delivery"]').click();
      const save = await waitFor(() => ready() && find('[data-work-action="delivery.configure"]'), "delivery configuration");
      save.click();
    }
    await waitFor(() => ready() && find("#work-graph-canvas")?.textContent.includes("Setup interviews"), "graph evidence");
    await waitFor(() => ready() && find(".work-graph-node.selected")?.dataset.workNodeId === "initiative-1-delivery"
      && ["Implement", "Verify"].every((title) => find("#work-graph-canvas").textContent.includes(title)), "saved delivery path");
    if (write) {
      await new Promise((resolve) => setTimeout(resolve, 3500));
      if (find("#work-graph-switch").getAttribute("aria-pressed") !== "true") throw new Error("Lost graph workspace");
    }
    const query = { type: "initiative", initiativeId: "initiative-1" };
    const read = async () => (await invoke("graph_query", { query })).initiative;
    const graph = await read();
    const evidence = graph.nodes.find((node) => node.title === "Setup interviews");
    if (!evidence || !graph.edges.some(({ from, to }) => from === "initiative-1-outcome" && to === evidence.id)) {
      throw new Error("Missing graph evidence relationship");
    }
    const command = {
      type: "applyAction", initiativeId: graph.id, expectedRevision: graph.revision,
      nodeId: "missing", actionId: "explore.add-evidence", input: { title: "Invalid" },
    };
    const rejected = await invoke("graph_dispatch", { command }).then(() => false, () => true);
    if (!rejected || JSON.stringify(graph) !== JSON.stringify(await read())) {
      throw new Error("Invalid graph action changed the initiative");
    }
  }
  async function checkManagedRun(write) {
    const list = () => invoke("run_list");
    const idle = () => !find("#work-graph-view").hasAttribute("aria-busy");
    const readyButton = (selector) => waitFor(() => {
      const button = find(selector);
      return idle() && button && !button.disabled && button;
    }, selector);
    const set = (selector, value) => {
      const field = find(selector);
      if (field.type === "checkbox") field.checked = value;
      else field.value = value;
      field.dispatchEvent(new Event("input", { bubbles: true }));
      field.dispatchEvent(new Event("change", { bubbles: true }));
    };
    const runAt = (revision) => waitFor(async () => {
      const [run] = await list();
      return idle() && run?.revision === revision && run;
    }, "Managed Run revision " + revision);
    async function reject(run, command) {
      const failure = await invoke("run_dispatch", {
        command: { runId: run.id, expectedRevision: run.revision, ...command },
      }).then(() => null, (error) => error);
      if (!["rejected", "conflict"].includes(failure?.code)
          || JSON.stringify(run) !== JSON.stringify((await list())[0])) {
        throw new Error("Native approval guard did not reject without mutating the run");
      }
    }

    if (write) {
      (await readyButton("#managed-run-create")).click();
      let run = await runAt(1);
      await reject(run, { type: "approve", phase: "tickets", artifactRevision: 1 });
      const save = async (phase, markdown, revision, fill = () => {}) => {
        await waitFor(() => find("#managed-run-phase"), "phase selector");
        set("#managed-run-phase", phase);
        await waitFor(() => find("#managed-run-markdown"), "artifact editor");
        set("#managed-run-markdown", markdown);
        fill();
        (await readyButton("#managed-run-save")).click();
        return runAt(revision);
      };
      const approve = async (revision) => {
        (await readyButton("#managed-run-approve")).click();
        return runAt(revision);
      };
      const beta = (await invoke("terminal_list")).find((item) => item.label === "Profile beta");

      const windows = find("#terminal-program").value === "powershell.exe";
      const capture = async () => {
        (await readyButton("#managed-run-capture")).click();
        await readyButton("#managed-run-save");
      };
      (await readyButton("#managed-run-workspace")).click();
      const workspaceId = await waitFor(() => Number(find("#managed-run-workspace")?.dataset.workspaceId), "selected Shape repository");
      await waitFor(() => [...(find("#managed-run-session")?.options ?? [])].some((item) => item.value === beta.sessionKey), "linked Shape session");
      set("#managed-run-session", beta.sessionKey);
      await capture();
      if (!find("#managed-run-evidence").textContent.includes("Initial reviewed vocabulary")) {
        throw new Error("Shape preview omitted the scoped repository documentation");
      }
      run = await save("shape", "# Shape notes", 2);
      const restarted = await invoke("terminal_restart", { id: beta.id, cols: 80, rows: 24 });
      const captureNative = () => invoke("run_capture_shape", {
        runId: run.id, sessionKey: beta.sessionKey, workspaceId,
      }).catch((error) => {
        if (error?.code === "rejected" && error.message.includes("must have output")) return null;
        throw error;
      });
      await waitFor(async () => (await captureNative())?.conversation.includes("profile-input-ready"), "restarted Shape session readiness");
      await invoke("terminal_input", {
        sessionId: restarted.processId,
        input: windows ? "shape-private-conversation\r" : "shape-private-conversation\n",
      });
      await waitFor(async () => (await captureNative())?.conversation.includes("private-terminal-shape-private-conversation"), "new linked terminal output");
      await invoke("terminal_stop", { sessionId: restarted.processId });
      await reject(run, { type: "approve", phase: "shape", artifactRevision: 2 });
      await capture();
      await save("shape", "# Reviewed conversation", 3);
      const expected = await invoke("editor_open", { id: workspaceId, relative: "CONTEXT.md" });
      await invoke("editor_save", { id: workspaceId, relative: "CONTEXT.md", expected, content: "Updated reviewed vocabulary\n" });
      await reject(await runAt(3), { type: "approve", phase: "shape", artifactRevision: 3 });
      await capture();
      run = await save("shape", "# Revised Shape notes", 4);
      if (run.approvals.length !== 0) throw new Error("Editing Shape preserved its stale approval");
      await reject(run, { type: "approve", phase: "shape", artifactRevision: 2 });
      run = await approve(5);
      const approvedDocs = await invoke("editor_open", { id: workspaceId, relative: "CONTEXT.md" });
      const drift = "Documentation changed after approval\n";
      await invoke("editor_save", { id: workspaceId, relative: "CONTEXT.md", expected: approvedDocs, content: drift });
      await reject(run, { type: "edit", artifact: { phase: "spec", markdown: "# Premature Spec" } });
      await invoke("editor_save", { id: workspaceId, relative: "CONTEXT.md", expected: drift, content: approvedDocs });
      run = await save("spec", "# Spec notes", 6);
      await reject(run, { type: "approve", phase: "spec", artifactRevision: 6 });
      set("#managed-run-test-seams", true);
      await approve(7);
      await save("tickets", "# Ticket notes", 8, () => set("#managed-run-tickets", JSON.stringify([{
        id: "setup", title: "Improve setup", dependencies: [], behavior: "Show permissions",
        acceptanceCriteria: ["Permissions visible"], testSeams: ["Repository setup fixture"],
        verificationGuidance: ["Run setup flow"], contextNotes: ["Keep existing failures visible"],
      }])));
      await approve(9);
      await waitFor(() => idle() && find("#managed-execution-action")?.textContent === "Start execution"
        && !find("#managed-execution-action").disabled, "start approved execution");
      find("#managed-execution-action").click();
    }
    await waitFor(() => idle() && find("#managed-run-phase"), "restored review controls");
    const run = await runAt(9);
    if (run.nodeId !== "initiative-1-delivery"
        || run.approvals.map((approval) => approval.artifactRevision).join(",") !== "4,6,8"
        || run.artifacts.map((entry) => entry.revision).join(",") !== "2,3,4,6,8"
        || !run.approvals[1].testSeamsConfirmed) {
      throw new Error("Missing exact approved Managed Run artifacts");
    }
    const execution = await waitFor(async () => {
      const item = (await invoke("run_execution_list")).find((entry) => entry.runId === run.id);
      if (item?.status === "failed") throw new Error("Managed Run fixture execution failed");
      return item?.status === "succeeded" && item;
    }, "successful Managed Run execution");
    await waitFor(() => find("#managed-execution-status")?.textContent.toLowerCase().includes("succeeded"),
      "successful run review status");
    if (execution.attempts.length !== 2 || execution.attempts.some((item) => item.status !== "succeeded")) {
      throw new Error("Expected one successful implementation and one successful verification attempt");
    }
    await waitFor(() => find('#work-graph-canvas [data-run-status="succeeded"]'), "successful Work Graph status");
    const attemptId = execution.attempts[0].id;
    const evidence = await invoke("run_execution_evidence", { runId: run.id, attemptId });
    if (agenticProfileSmokePhase === "restore-unprotected") {
      if (evidence !== null) throw new Error("Unprotected worker evidence survived relaunch");
    } else if (!evidence?.includes("managed-worker-fixture")) {
      throw new Error("Readable worker evidence was missing the fixture output");
    } else {
      const summary = await waitFor(() => find(`[data-attempt-id="${attemptId}"] summary`), "worker attempt evidence control");
      summary.click();
      await waitFor(() => find(`[data-attempt-id="${attemptId}"] .managed-attempt-evidence`)?.textContent.includes("managed-worker-fixture"),
        "readable worker evidence preview");
    }
    if (!write) {
      const beta = (await invoke("terminal_list")).find((item) => item.label === "Profile beta");
      const workspace = await invoke("workspace_pick");
      const captured = await invoke("run_capture_shape", {
        runId: run.id, sessionKey: beta.sessionKey, workspaceId: workspace.id,
      }).catch((error) => error);
      const approved = run.artifacts.find((entry) => entry.revision === 4).artifact;
      if (agenticProfileSmokePhase === "restore") {
        if (captured.documentationRevision !== approved.documentationRevision) {
          throw new Error("Protected Shape evidence did not match approved evidence after relaunch");
        }
      } else if (captured.code !== "rejected") {
        throw new Error("Shape conversation was restored with history protection unavailable");
      }
    }
  }

  window.addEventListener("DOMContentLoaded", async () => {
    try {
      await waitFor(() => !find("#terminal-start").disabled, "terminal initialization");
      if (agenticProfileSmokePhase === "write") await writeProfile();
      else await restoreProfile(agenticProfileSmokePhase === "restore");
      await checkGraph(agenticProfileSmokePhase === 'write');
      if (agenticProfileSmokePhase === "write") await checkSessionLink(true);
      await checkManagedRun(agenticProfileSmokePhase === "write");
      if (agenticProfileSmokePhase !== "write") await checkSessionLink(false);
      await invoke("health", { diagnostic: "profile-smoke-ready" });
    } catch (error) {
      await invoke("health", { diagnostic: `profile-smoke-error: ${error instanceof Error ? error.message : JSON.stringify(error)}` });
    }
  }, { once: true });
})();
