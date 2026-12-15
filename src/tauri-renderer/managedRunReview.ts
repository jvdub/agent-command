import { nativeRuns } from "./native";
import type { RunArtifact } from "./generated/bindings";

const phases = ["shape", "spec", "tickets"] as const;
const labels = { shape: "Shape", spec: "Spec", tickets: "Tickets" };
type Run = Awaited<ReturnType<typeof nativeRuns.list>>[number];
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
) {
  let run = (await nativeRuns.list()).find((item) => item.initiativeId === initiativeId && item.nodeId === nodeId);
  let phase: typeof phases[number] = phases[Math.min(run?.approvals.length ?? 0, phases.length - 1)];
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
    const conversation = document.createElement("input");
    conversation.type = "number";
    conversation.min = "1";
    conversation.value = artifact?.phase === "shape" ? String(artifact.conversationRevision) : "";
    const documentation = document.createElement("input");
    documentation.value = artifact?.phase === "shape" ? artifact.documentationRevision : "";
    const tickets = document.createElement("textarea");
    tickets.rows = 6;
    tickets.value = artifact?.phase === "tickets" ? JSON.stringify(artifact.tickets, null, 2) : "[]";
    const confirmed = document.createElement("input");
    confirmed.type = "checkbox";
    confirmed.checked = approval?.testSeamsConfirmed ?? false;
    confirmed.disabled = Boolean(approval) || !editable;
    conversation.disabled = documentation.disabled = tickets.disabled = !editable;
    panel.append(field("Phase", picker, "managed-run-phase"), status,
      field(`${labels[phase]} Markdown`, markdown, "managed-run-markdown"));
    if (phase === "shape") panel.append(
      field("Conversation revision (manual reference)", conversation, "managed-run-conversation-revision"),
      field("Documentation revision (manual reference)", documentation, "managed-run-documentation-revision"),
    );
    if (phase === "tickets") panel.append(field("Ticket dependency graph (JSON)", tickets, "managed-run-tickets"));
    if (phase === "spec") panel.append(field("I reviewed the Spec test seams", confirmed, "managed-run-test-seams"));

    const save = button("managed-run-save", "Save revision", () => void interact(async () => {
      const base = { markdown: markdown.value };
      let draft: RunArtifact;
      switch (phase) {
        case "shape":
          draft = { phase, ...base, conversationRevision: conversation.valueAsNumber, documentationRevision: documentation.value };
          if (!Number.isSafeInteger(draft.conversationRevision) || draft.conversationRevision <= 0) {
            throw new Error("Enter a positive conversation revision.");
          }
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
    const updateApproval = () => {
      approve.disabled = !editable || !latest || !currentInputs || Boolean(approval) ||
        (phase === "spec" && !confirmed.checked) ||
        markdown.value !== (artifact?.markdown ?? "") ||
        (phase === "shape" && artifact?.phase === "shape" &&
          (conversation.valueAsNumber !== artifact.conversationRevision || documentation.value !== artifact.documentationRevision)) ||
        (phase === "tickets" && artifact?.phase === "tickets" && tickets.value !== JSON.stringify(artifact.tickets, null, 2));
    };
    [confirmed, markdown, conversation, documentation, tickets].forEach((control) =>
      control.addEventListener("input", updateApproval));
    updateApproval();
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
    if (run) renderReview(run);
    else panel.append(button("managed-run-create", "Create Managed Run", () => void interact(async () => {
      run = await nativeRuns.dispatch({ type: "create", initiativeId, nodeId, title });
      render();
    })));
  }

  render();
}
