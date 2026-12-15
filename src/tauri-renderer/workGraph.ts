import "../renderer/workGraph.css";
import "./workGraph.css";
import { createWorkGraphView } from "../renderer/workGraphView.js";
import { nativeGraph } from "./native";

export function mountWorkGraph() {
  const dialog = document.querySelector<HTMLDialogElement>("#graph-dialog")!;
  const open = document.querySelector<HTMLButtonElement>("#work-graph-switch")!;
  const close = document.querySelector<HTMLButtonElement>("#sessions-switch")!;
  const error = document.querySelector<HTMLElement>("#graph-error")!;
  const graph = createWorkGraphView({
    agenticApp: nativeGraph,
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
    graph.hide();
    open.setAttribute("aria-pressed", "false");
  });
  // Keep terminal shortcuts out of the graph while preserving native Escape handling.
  dialog.addEventListener("keydown", (event) => event.stopPropagation());
}
