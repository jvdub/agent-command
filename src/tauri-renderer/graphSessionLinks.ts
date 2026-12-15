import type {
  GraphResult_Serialize as GraphResult,
  SessionSummary_Serialize as Session,
} from "./generated/bindings";
import { nativeGraph, nativeTerminal } from "./native";

export type OpenSession = (records: Session[], target: Session) => () => void;
type Interact = (operation: () => Promise<void>) => Promise<void>;

export function createSessionLinks(dialog: HTMLDialogElement, openSession: OpenSession) {
  let timer: number | undefined;

  function stop() {
    window.clearTimeout(timer);
  }

  async function mount(
    panel: HTMLElement, graph: GraphResult, interact: Interact, refresh: () => Promise<void>,
  ) {
    stop();
    panel.replaceChildren();
    const { initiative, inspector } = graph;
    if (!initiative || !inspector) return;
    const current = () => dialog.open && panel.isConnected;
    const { id: initiativeId, revision: expectedRevision, status: initiativeStatus } = initiative;
    const { sessions, node } = inspector;
    const linkedKeys = new Set(sessions.map((link) => link.sessionKey));
    let previous = "";

    function render(records: Session[]) {
      const named = records.filter((record) => record.ownerId === null && record.sessionKey);
      const snapshot = JSON.stringify(named);
      if (snapshot === previous) return;
      previous = snapshot;
      const fragment = document.createDocumentFragment();
      for (const link of sessions) {
        const target = named.find((item) => item.sessionKey === link.sessionKey && item.id === link.sessionId);
        const button = document.createElement("button");
        button.className = "secondary work-graph-linked-session";
        button.type = "button";
        button.disabled = !target;
        button.dataset.state = !target ? "missing" : target.isRunning ? "running" : "stopped";
        button.textContent = target
          ? `Open ${target.label} (${button.dataset.state})`
          : "Linked session unavailable";
        if (target) {
          button.dataset.sessionId = String(target.id);
          button.addEventListener("click", () => void interact(async () => {
            const fresh = await nativeTerminal.list();
            if (!current()) return;
            const resolved = fresh.find((item) =>
              item.ownerId === null && item.sessionKey === link.sessionKey && item.id === link.sessionId);
            if (!resolved) {
              render(fresh);
              throw new Error("This linked session is no longer available.");
            }
            const focus = openSession(fresh, resolved);
            dialog.close();
            focus();
          }));
        }
        fragment.append(button);
      }

      if (initiativeStatus !== "active") {
        panel.replaceChildren(fragment);
        return;
      }

      const choices = named.filter((item) => !linkedKeys.has(item.sessionKey));
      const picker = document.createElement("select");
      picker.id = "graph-session-picker";
      picker.setAttribute("aria-label", "Session to link");
      const selected = panel.querySelector<HTMLSelectElement>("select")?.selectedOptions[0]?.dataset.key;
      for (const item of choices) {
        const option = new Option(`${item.label} (#${item.id})`, String(item.id));
        option.dataset.key = item.sessionKey!;
        option.selected = selected === item.sessionKey;
        picker.add(option);
      }
      const linkButton = document.createElement("button");
      linkButton.id = "graph-link-session";
      linkButton.type = "button";
      linkButton.textContent = "Link session";
      if (!choices.length) {
        picker.add(new Option("No other named sessions", ""));
        picker.disabled = linkButton.disabled = true;
      }
      linkButton.addEventListener("click", () => void interact(async () => {
        const target = choices.find((choice) => choice.id === Number(picker.value));
        if (!target?.sessionKey || !current()) return;
        await nativeGraph.dispatchWorkGraph({
          type: "linkSession",
          initiativeId,
          expectedRevision,
          nodeId: node.id,
          sessionId: target.id,
          sessionKey: target.sessionKey,
        });
        if (current()) await refresh();
      }));
      fragment.append(picker, linkButton);
      panel.replaceChildren(fragment);
    }

    // Background PTYs can exit while this dialog is open. Only update the links,
    // leaving any unsaved action fields in the inspector intact.
    async function sync() {
      if (!current()) return;
      try {
        const records = await nativeTerminal.list();
        if (current()) render(records);
      } catch {
        previous = "";
        if (current()) panel.textContent = "Session list unavailable. Retrying…";
      } finally {
        if (current()) timer = window.setTimeout(sync, 2000);
      }
    }
    await sync();
  }
  return { mount, stop };
}
