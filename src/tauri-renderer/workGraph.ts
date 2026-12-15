import "../renderer/workGraph.css";
import "./workGraph.css";
import { createWorkGraphView } from "../renderer/workGraphView.js";
import { nativeGraph } from "./native";
import { createSessionLinks, type OpenSession } from "./graphSessionLinks";

export function mountWorkGraph(openSession: OpenSession) {
  const dialog = document.querySelector<HTMLDialogElement>("#graph-dialog")!;
  const open = document.querySelector<HTMLButtonElement>("#work-graph-switch")!;
  const close = document.querySelector<HTMLButtonElement>("#sessions-switch")!;
  const error = document.querySelector<HTMLElement>("#graph-error")!;
  const links = createSessionLinks(dialog, openSession);
  const graph = createWorkGraphView({
    agenticApp: nativeGraph,
    onInspect: links.mount,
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
