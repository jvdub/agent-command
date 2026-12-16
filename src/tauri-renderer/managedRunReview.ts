import { mountRunExecution } from "./managedRunExecution";
import { nativeRuns } from "./native";
import type { LinkedSession_Serialize, RunArtifact, SelectedWorkspace } from "./generated/bindings";

const phases = ["shape", "spec", "tickets"] as const;
const labels = { shape: "Shape", spec: "Spec", tickets: "Tickets" };
type Run = Awaited<ReturnType<typeof nativeRuns.list>>[number];
export type PickRepository = () => Promise<SelectedWorkspace | undefined>;
type Interact = (operation: () => Promise<void>) => Promise<void>;

function field<T extends HTMLElement>(label: string, control: T, id: string) {
  const wrapper = document.createElement("label");
  control.id = id;
  wrapper.append(label, control);
  return wrapper;
}

function button(id: string, label: string, action: () => void) {
  const control = document.createElement("button");
  control.id = id;
  control.type = "button";
  control.textContent = label;
  control.addEventListener("click", action);
  return control;
}

export async function mountRunReview(
  panel: HTMLElement,
  initiativeId: string,
  nodeId: string,
  title: string,
  interact: Interact,
  linkedSessions: LinkedSession_Serialize[],
  pickRepository: PickRepository,
) {
  let run = (await nativeRuns.list()).find((item) => item.initiativeId === initiativeId && item.nodeId === nodeId);
  let phase: typeof phases[number] = phases[Math.min(run?.approvals.length ?? 0, phases.length - 1)];
  let workspace: SelectedWorkspace | null = null;
  let sessionKey = linkedSessions.find((link) => link.sessionId !== null)?.sessionKey ?? "";
  let evidence: Awaited<ReturnType<typeof nativeRuns.captureShape>> | null = null;
  const heading = document.createElement("h3");
  heading.textContent = "Managed Run review";

  function renderReview(current: Run) {
    const index = phases.indexOf(phase);
    const revisions = current.artifacts.filter((entry) => entry.artifact.phase === phase);
    const latest = revisions.at(-1);
    const artifact = latest?.artifact;
    const editable = current.approvals.length >= index;
    const approval = current.approvals.find((entry) => entry.phase === phase);
    const currentInputs = latest?.upstream === undefined ? false : latest.upstream.every(
      (entry, offset) => entry.artifactRevision === current.approvals[offset]?.artifactRevision,
    );
    const picker = document.createElement("select");
    phases.forEach((option) => picker.add(new Option(labels[option], option)));
    picker.value = phase;
    picker.addEventListener("change", () => {
      const selected = phases.find((option) => option === picker.value);
      if (selected) phase = selected;
      render();
    });
    const status = document.createElement("p");
    status.id = "managed-run-review-status";
    status.textContent = approval ? `Approved revision ${approval.artifactRevision}` :
      !editable ? "Approve the preceding phase first." : latest ?
        currentInputs ? `Review revision ${latest.revision}` : "Save a new revision against the current upstream approvals." :
        "Save a revision for review.";
    const markdown = document.createElement("textarea");
    markdown.rows = 8;
    markdown.value = artifact?.markdown ?? "";
    markdown.disabled = !editable;
    const tickets = document.createElement("textarea");
    tickets.rows = 6;
    tickets.value = artifact?.phase === "tickets" ? JSON.stringify(artifact.tickets, null, 2) : "[]";
    const confirmed = document.createElement("input");
    confirmed.type = "checkbox";
    confirmed.checked = approval?.testSeamsConfirmed ?? false;
    confirmed.disabled = Boolean(approval) || !editable;
    tickets.disabled = !editable;
    panel.append(field("Phase", picker, "managed-run-phase"), status,
      field(`${labels[phase]} Markdown`, markdown, "managed-run-markdown"));
    let refreshEvidence = () => {};
    if (phase === "shape") {
      const sessions = document.createElement("select");
      const available = linkedSessions.filter((link) => link.sessionId !== null);
      if (!available.length) sessions.add(new Option("Link a session to this delivery node", ""));
      for (const link of available) sessions.add(new Option(link.label, link.sessionKey));
      sessions.value = sessionKey;
      sessions.disabled = !available.length;
      sessions.addEventListener("change", () => {
        sessionKey = sessions.value;
        evidence = null;
        refreshEvidence();
      });
      const chooseWorkspace = button("managed-run-workspace", "Choose repository", () => void interact(async () => {
        const picked = await pickRepository();
        if (!picked) return;
        workspace = picked;
        evidence = null;
        refreshEvidence();
      }));
      const capture = button("managed-run-capture", "Capture Shape evidence", () => void interact(async () => {
        if (!workspace || !sessionKey) return;
        evidence = null;
        refreshEvidence();
        evidence = await nativeRuns.captureShape(current.id, sessionKey, workspace.id);
        refreshEvidence();
      }));
      const review = document.createElement("section");
      review.id = "managed-run-evidence";
      refreshEvidence = () => {
        chooseWorkspace.textContent = workspace ? `Repository: ${workspace.name}` : "Choose repository";
        chooseWorkspace.dataset.workspaceId = workspace ? String(workspace.id) : "";
        capture.disabled = !workspace || !sessionKey;
        review.replaceChildren();
        if (evidence) {
          for (const [label, value] of [
            ["Session conversation", evidence.conversation],
            ["Repository documentation", evidence.documentation],
          ]) {
            const details = document.createElement("details");
            details.open = true;
            const summary = document.createElement("summary");
            summary.textContent = label;
            const content = document.createElement("pre");
            content.textContent = value;
            details.append(summary, content);
            review.append(details);
          }
        }
        updateActions();
      };
      panel.append(field("Linked session", sessions, "managed-run-session"), chooseWorkspace, capture, review);
    }
    if (phase === "tickets") panel.append(field("Ticket dependency graph (JSON)", tickets, "managed-run-tickets"));
    if (phase === "spec") panel.append(field("I reviewed the Spec test seams", confirmed, "managed-run-test-seams"));

    const save = button("managed-run-save", "Save revision", () => void interact(async () => {
      const base = { markdown: markdown.value };
      let draft: RunArtifact;
      switch (phase) {
        case "shape":
          if (!evidence) throw new Error("Capture the linked session and repository evidence first.");
          draft = { phase, ...base, conversationRevision: evidence.conversationRevision,
            documentationRevision: evidence.documentationRevision };
          break;
        case "spec":
          draft = { phase, ...base };
          break;
        case "tickets":
          draft = { phase, ...base, tickets: JSON.parse(tickets.value) };
          break;
      }
      run = await nativeRuns.dispatch({ type: "edit", runId: current.id, expectedRevision: current.revision, artifact: draft });
      render();
    }));
    save.disabled = !editable;
    const approve = button("managed-run-approve", "Approve saved revision", () => void interact(async () => {
      if (!latest) return;
      run = await nativeRuns.dispatch({ type: "approve", runId: current.id, expectedRevision: current.revision,
        phase, artifactRevision: latest.revision, testSeamsConfirmed: confirmed.checked });
      render();
    }));
    const updateActions = () => {
      save.disabled = !editable || (phase === "shape" && !evidence);
      approve.disabled = !editable || !latest || !currentInputs || Boolean(approval) ||
        (phase === "spec" && !confirmed.checked) ||
        markdown.value !== (artifact?.markdown ?? "") ||
        (phase === "shape" && artifact?.phase === "shape" &&
          (!evidence || evidence.conversationRevision !== artifact.conversationRevision ||
            evidence.documentationRevision !== artifact.documentationRevision)) ||
        (phase === "tickets" && artifact?.phase === "tickets" && tickets.value !== JSON.stringify(artifact.tickets, null, 2));
    };
    [confirmed, markdown, tickets].forEach((control) =>
      control.addEventListener("input", updateActions));
    if (phase === "shape") refreshEvidence();
    else updateActions();
    panel.append(save, approve);
    if (revisions.length > 1) {
      const history = document.createElement("details");
      const caption = document.createElement("summary");
      caption.textContent = "Previous revisions";
      history.append(caption);
      for (const revision of revisions.slice(0, -1).reverse()) {
        const id = document.createElement("h4");
        id.textContent = `Revision ${revision.revision}`;
        const content = document.createElement("pre");
        content.textContent = revision.artifact.markdown;
        history.append(id, content);
      }
      panel.append(history);
    }
  }

  function render() {
    panel.replaceChildren(heading);
    if (run) {
      renderReview(run);
      if (phase === "tickets") {
        const execution = document.createElement("section");
        panel.append(execution);
        mountRunExecution(execution, run.id, run.approvals.find((item) => item.phase === "tickets")?.artifactRevision,
          workspace?.id, interact);
      }
    }
    else panel.append(button("managed-run-create", "Create Managed Run", () => void interact(async () => {
      run = await nativeRuns.dispatch({ type: "create", initiativeId, nodeId, title });
      render();
    })));
  }

  render();
}
