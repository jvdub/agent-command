import "../renderer/workGraph.css";
import "./workGraph.css";
import { createWorkGraphView } from "../renderer/workGraphView.js";
import { nativeExecution, nativeGraph, nativeRuns } from "./native";
import { mountRunReview, type PickRepository } from "./managedRunReview";
import { createSessionLinks, type OpenSession } from "./graphSessionLinks";

export function mountWorkGraph(openSession: OpenSession, pickRepository: PickRepository) {
  const dialog = document.querySelector<HTMLDialogElement>("#graph-dialog")!;
  const open = document.querySelector<HTMLButtonElement>("#work-graph-switch")!;
  const close = document.querySelector<HTMLButtonElement>("#sessions-switch")!;
  const error = document.querySelector<HTMLElement>("#graph-error")!;
  const links = createSessionLinks(dialog, openSession);
  const graph = createWorkGraphView({
    agenticApp: nativeGraph,
    async onInspect(...args: Parameters<typeof links.mount>) {
      await links.mount(...args);
      const [panel, { initiative, inspector }, interact] = args;
      if (initiative?.status !== "active" || inspector?.node.kind !== "delivery") return;
      const review = document.createElement("section");
      review.id = "managed-run-review";
      panel.after(review);
      await mountRunReview(review, initiative.id, inspector.node.id, initiative.title, interact, inspector.sessions, pickRepository);
    },
    activateView() {
      dialog.showModal();
      open.setAttribute("aria-pressed", "true");
    },
    setStatus(_status: string, message: string) {
      error.textContent = message;
    },
  });

  let statusTimer: number | undefined;
  let statusGeneration = 0;

  async function refreshExecutionStatus(generation: number) {
    if (!dialog.open || generation !== statusGeneration) return;
    try {
      const [runs, executions] = await Promise.all([nativeRuns.list(), nativeExecution.list()]);
      if (!dialog.open || generation !== statusGeneration) return;
      const byRun = new Map(executions.map((execution) => [execution.runId, execution.status]));
      const byNode = new Map(runs.map((run) => [run.nodeId, byRun.get(run.id)]));
      for (const node of dialog.querySelectorAll<HTMLElement>("#work-graph-canvas [data-work-node-id]")) {
        const status = byNode.get(node.dataset.workNodeId ?? "");
        const badge = node.querySelector<HTMLElement>("[data-run-status]");
        if (!status) badge?.remove();
        else if (badge?.dataset.runStatus !== status) {
          const next = badge ?? document.createElement("span");
          next.dataset.runStatus = status;
          next.textContent = `Execution: ${status}`;
          if (!badge) node.append(next);
        }
      }
    } catch {
      // The graph remains usable while the execution service is unavailable.
    } finally {
      if (dialog.open && generation === statusGeneration) {
        statusTimer = window.setTimeout(() => void refreshExecutionStatus(generation), 1000);
      }
    }
  }

  open.addEventListener("click", async () => {
    await graph.show();
    void refreshExecutionStatus(++statusGeneration);
  });
  close.addEventListener("click", () => dialog.close());
  dialog.addEventListener("close", () => {
    ++statusGeneration;
    window.clearTimeout(statusTimer);
    for (const evidence of dialog.querySelectorAll(".managed-attempt-evidence")) evidence.replaceChildren();
    links.stop();
    graph.hide();
    open.setAttribute("aria-pressed", "false");
  });
  // Keep terminal shortcuts out of the graph while preserving native Escape handling.
  dialog.addEventListener("keydown", (event) => event.stopPropagation());
}
