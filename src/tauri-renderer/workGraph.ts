import "../renderer/workGraph.css";
import "./workGraph.css";
import { createWorkGraphView } from "../renderer/workGraphView.js";
import { nativeGraph } from "./native";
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

  open.addEventListener("click", () => void graph.show());
  close.addEventListener("click", () => dialog.close());
  dialog.addEventListener("close", () => {
    links.stop();
    graph.hide();
    open.setAttribute("aria-pressed", "false");
  });
  // Keep terminal shortcuts out of the graph while preserving native Escape handling.
  dialog.addEventListener("keydown", (event) => event.stopPropagation());
}
