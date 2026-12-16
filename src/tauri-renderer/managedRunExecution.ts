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
    attempts.replaceChildren(...(execution?.attempts ?? []).map((attempt) => {
      const row = document.createElement("li");
      row.textContent = `${attempt.ticketId} · ${attempt.role} · ${attempt.status}`;
      return row;
    }));
  }

  async function refresh() {
    if (!panel.isConnected) return;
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
      status.textContent = "Execution status unavailable.";
    } finally {
      if (panel.isConnected) window.setTimeout(() => void refresh(), 1000);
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
