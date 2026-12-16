import type { Provider } from "./generated/bindings";
import { nativeExecution } from "./native";

export function mountRunExecution(
  panel: HTMLElement, runId: string, approvedRevision: number | undefined,
  workspaceId: number | undefined, interact: (operation: () => Promise<void>) => Promise<void>,
) {
  const heading = document.createElement("h4");
  heading.textContent = "Execution";
  const status = document.createElement("p");
  status.id = "managed-execution-status";
  status.setAttribute("role", "status");
  const provider = document.createElement("select");
  provider.setAttribute("aria-label", "Worker provider");
  for (const [label, value] of [["Codex", "codex"], ["Claude", "claude"], ["OpenCode", "openCode"]]) {
    provider.add(new Option(label, value));
  }
  const action = document.createElement("button");
  action.type = "button";
  action.id = "managed-execution-action";
  action.disabled = true;
  const attempts = document.createElement("ol");
  let execution: Awaited<ReturnType<typeof nativeExecution.list>>[number] | undefined;
  let signature = "";
  let checked = false;
  const dialog = panel.closest("dialog");
  const visible = () => panel.isConnected && (dialog?.open ?? true);
  panel.append(heading, status, provider, action, attempts);

  function render() {
    const active = execution?.status === "running" || execution?.status === "queued";
    const retry = execution && ["failed", "interrupted", "cancelled"].includes(execution.status);
    status.textContent = execution
      ? `${execution.status} · ${execution.usage.inputTokens} input tokens · ${execution.usage.outputTokens} output tokens`
      : workspaceId === undefined
        ? "Capture Shape evidence from the approved repository before starting."
        : "Ready after Tickets approval.";
    provider.hidden = Boolean(execution);
    action.textContent = active ? "Cancel execution" : retry ? "Retry execution" : "Start execution";
    action.disabled = !checked || (!active && (!approvedRevision || workspaceId === undefined
      || Boolean(execution && (!retry || execution.approvedRevision !== approvedRevision))));
    for (const attempt of execution?.attempts ?? []) {
      let row = attempts.querySelector<HTMLLIElement>(`[data-attempt-id="${attempt.id}"]`);
      if (!row) {
        row = document.createElement("li");
        row.dataset.attemptId = String(attempt.id);
        attempts.append(row);
      }
      let label = row.querySelector("summary, span");
      if (!label || (attempt.status !== "running" && label.tagName === "SPAN")) {
        label = document.createElement(attempt.status === "running" ? "span" : "summary");
        row.replaceChildren();
        if (attempt.status === "running") {
          row.append(label);
        } else {
          const details = document.createElement("details");
          const evidence = document.createElement("pre");
          evidence.className = "managed-attempt-evidence";
          details.append(label, evidence);
          row.append(details);
          details.addEventListener("toggle", async () => {
            if (!details.open) {
              evidence.textContent = "";
              return;
            }
            evidence.textContent = "Loading evidence…";
            try {
              const output = await nativeExecution.evidence(runId, attempt.id);
              if (details.open && details.isConnected && visible()) evidence.textContent = output ?? "No evidence available.";
            } catch {
              if (details.open && details.isConnected && visible()) evidence.textContent = "Evidence could not be loaded.";
            }
          });
        }
      }
      label.textContent = `${attempt.ticketId} · ${attempt.role} · ${attempt.status}`;
    }
  }
  async function refresh() {
    if (!visible()) return;
    try {
      const current = (await nativeExecution.list()).find((entry) => entry.runId === runId);
      const nextSignature = JSON.stringify(current ?? null);
      if (signature !== nextSignature) {
        execution = current;
        signature = nextSignature;
        checked = true;
        render();
      }
    } catch {
      signature = "";
      checked = false;
      action.disabled = true;
      status.textContent = "Execution status unavailable.";
    } finally {
      if (visible()) window.setTimeout(() => void refresh(), 1000);
    }
  }

  action.addEventListener("click", () => void interact(async () => {
    if (execution?.status === "running" || execution?.status === "queued") {
      await nativeExecution.cancel(runId);
    } else if (approvedRevision && workspaceId !== undefined) {
      execution = await nativeExecution.start(runId, approvedRevision, workspaceId, provider.value as Provider, Boolean(execution));
      render();
    }
  }));
  void refresh();
}
