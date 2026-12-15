function escapeHtml(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function nodeStateLabel(state) {
  return String(state || "not_started").replaceAll("_", " ");
}

function renderWorkGraphCanvas(projection, selectedNodeId) {
  if (!projection?.nodes?.length) return '<p class="work-graph-empty">No work nodes yet.</p>';
  const modulesByRegion = new Map((projection.regions || []).map((region) => [region.id, new Set(region.modules || [])]));
  return (projection.regions || []).map((region) => {
    const moduleIds = modulesByRegion.get(region.id) || new Set();
    const nodes = projection.nodes.filter((node) => moduleIds.has(node.moduleId));
    const roots = nodes.filter((node) => !node.parentId);
    const childrenByParent = new Map();
    for (const node of nodes.filter((candidate) => candidate.parentId)) {
      if (!childrenByParent.has(node.parentId)) childrenByParent.set(node.parentId, []);
      childrenByParent.get(node.parentId).push(node);
    }
    const renderNode = (node) => {
      const children = childrenByParent.get(node.id) || [];
      return `<div class="work-graph-node-stack">
        <button type="button" class="work-graph-node work-graph-node-${escapeHtml(node.state)} ${selectedNodeId === node.id ? "selected" : ""}" data-work-node-id="${escapeHtml(node.id)}" aria-pressed="${selectedNodeId === node.id}">
          <span class="work-graph-node-kind">${escapeHtml(node.kind)}</span>
          <strong>${escapeHtml(node.title)}</strong>
          <span>${escapeHtml(nodeStateLabel(node.state))}${node.sessionCount ? ` · ${node.sessionCount} session${node.sessionCount === 1 ? "" : "s"}` : ""}</span>
        </button>
        ${children.length ? `<div class="work-graph-children">${children.map(renderNode).join("")}</div>` : ""}
      </div>`;
    };
    return `<section class="work-graph-region work-graph-region-${escapeHtml(region.id)}" data-region-id="${escapeHtml(region.id)}">
      <header><p class="eyebrow">Product lifecycle</p><h3>${escapeHtml(region.title)}</h3><span>${nodes.length} node${nodes.length === 1 ? "" : "s"}</span></header>
      <div class="work-graph-region-nodes">${roots.map(renderNode).join("")}</div>
    </section>`;
  }).join('<div class="work-graph-region-arrow" aria-hidden="true">→</div>');
}

function renderWorkGraphInspector(inspector, initiative) {
  if (!inspector?.node) {
    return '<div class="work-graph-inspector-empty"><p class="eyebrow">Selected node</p><h2>Select work on the graph</h2><p>Choose a node to inspect its meaning, risks, actions, sessions, and history.</p></div>';
  }
  const node = inspector.node;
  const unknowns = inspector.unknowns?.length
    ? `<ul>${inspector.unknowns.map((item) => `<li>${escapeHtml(item)}</li>`).join("")}</ul>`
    : '<p class="status-meta">No unresolved requirements recorded.</p>';
  const sessions = inspector.sessions?.length
    ? inspector.sessions.map((link) => `<button type="button" class="secondary work-graph-linked-session" data-session-id="${escapeHtml(link.sessionId)}">Open ${escapeHtml(link.role)} session</button>`).join("")
    : '<p class="status-meta">No linked sessions.</p>';
  const history = inspector.history?.slice(-8).reverse().map((event) => {
    const at = /^\d{13}$/.test(event.at) ? new Date(Number(event.at)).toLocaleString() : event.at;
    return `<li><span>${escapeHtml(event.message)}</span><time>${escapeHtml(at)}</time></li>`;
  }).join("") || "";
  const proposals = (inspector.proposals || []).filter((proposal) => proposal.status === "pending").map((proposal) => {
    const changes = proposal.changes || {};
    const learning = [
      ...(changes.evidence || []).map((item) => `<li><strong>Evidence:</strong> ${escapeHtml(item.title)}</li>`),
      ...(changes.assumptions || []).map((item) => `<li><strong>Assumption:</strong> ${escapeHtml(item.title)}</li>`),
      ...(changes.unknowns || []).map((item) => `<li><strong>Unknown:</strong> ${escapeHtml(item)}</li>`),
      ...(changes.experiments || []).map((item) => `<li><strong>Experiment:</strong> ${escapeHtml(item.title)}</li>`),
    ].join("");
    return `<article class="work-graph-proposal"><h4>${escapeHtml(proposal.title)}</h4><p><strong>Desired outcome:</strong> ${escapeHtml(changes.desiredOutcome)}</p><p><strong>Target customer:</strong> ${escapeHtml(changes.targetCustomer)}</p><ul>${learning}</ul></article>`;
  }).join("");
  const actions = (inspector.actions || [])
    .filter((action) => action.id !== "delivery.configure")
    .map((action) => `<button type="button" class="${action.kind === "session" ? "" : "secondary"}" data-work-action="${escapeHtml(action.id)}">${escapeHtml(action.label)}</button>`).join("");
  const capabilities = node.kind === "delivery"
    ? `<fieldset class="work-graph-capabilities"><legend>Delivery capabilities</legend>${["shape", "spec", "tickets", "implement", "verify", "accept"].map((capability) => `<label><input type="checkbox" value="${capability}" ${node.data?.capabilities?.includes(capability) ? "checked" : ""} ${["implement", "verify"].includes(capability) ? "disabled" : ""}> ${escapeHtml(capability)}</label>`).join("")}<button type="button" class="secondary" data-work-action="delivery.configure">Save path</button></fieldset>`
    : "";
  const exploreModuleId = initiative.modules?.find((module) => module.kind === "explore")?.id;
  const exploreInputs = node.moduleId === exploreModuleId
    ? `<fieldset class="work-graph-action-inputs"><legend>Action details</legend>
      <label><span>Title</span><input data-work-action-title placeholder="Name the evidence, assumption, alternative, or bet"></label>
      <label><span>Evidence, rationale, or assessment</span><textarea data-work-action-summary rows="3" placeholder="What do we know, believe, or need to assess?"></textarea></label>
      <label><span>Target customer</span><input data-work-target-customer placeholder="Who is this bet for?"></label>
      <label><span>Success measures</span><input data-work-success-measures placeholder="Separate measures with semicolons"></label>
      <label><span>Accepted uncertainty</span><textarea data-work-accepted-uncertainty rows="2" placeholder="What uncertainty are we explicitly accepting?"></textarea></label>
      <div class="work-graph-risk-inputs"><label><span>Risk dimension</span><select data-work-risk-dimension><option value="value">Value</option><option value="usability">Usability</option><option value="feasibility">Feasibility</option><option value="viability">Viability</option></select></label>
      <label><span>Risk level</span><select data-work-risk-level><option value="low">Low</option><option value="medium">Medium</option><option value="high">High</option></select></label></div>
    </fieldset>`
    : "";
  const acceptedFraming = node.kind === "outcome" && node.data?.targetCustomer
    ? `<section><h3>Accepted framing</h3><dl class="work-graph-framing"><div><dt>Desired outcome</dt><dd>${escapeHtml(node.data.desiredOutcome)}</dd></div><div><dt>Target customer</dt><dd>${escapeHtml(node.data.targetCustomer)}</dd></div></dl></section>` : "";
  const sessionPurpose = node.kind === "outcome"
    ? "Assess this opportunity collaboratively and propose evidence, assumptions, unknowns, risks, and the smallest useful discovery moves."
    : `Work on ${node.title} in service of ${initiative.desiredOutcome}`;
  const purposeInput = inspector.actions?.some((action) => action.kind === "session")
    ? `<label class="work-graph-purpose"><span>Session purpose</span><textarea data-work-session-purpose rows="3" placeholder="What should this session accomplish?">${escapeHtml(sessionPurpose)}</textarea></label>`
    : "";
  return `<div class="work-graph-inspector-content">
    <p class="eyebrow">${escapeHtml(node.kind)}</p>
    <h2>${escapeHtml(node.title)}</h2>
    <p>${escapeHtml(node.summary || inspector.meaning)}</p>
    <section><h3>Suggested next move</h3><p>${escapeHtml(inspector.suggestedMove || "Choose the next useful action.")}</p></section>
    <section><h3>Unknowns and risks</h3>${unknowns}</section>
    ${acceptedFraming}
    ${capabilities}
    ${exploreInputs}
    ${proposals ? `<section><h3>Contribution proposal</h3>${proposals}</section>` : ""}
    ${actions ? `<section><h3>Actions</h3>${purposeInput}<div class="button-row">${actions}</div></section>` : ""}
    ${inspector.sessions ? `<section><h3>Sessions</h3><div class="work-graph-session-links">${sessions}</div></section>` : ""}
    <section><h3>History</h3>${history ? `<ol class="work-graph-history">${history}</ol>` : '<p class="status-meta">No node history yet.</p>'}</section>
  </div>`;
}

function createWorkGraphView(options) {
  const { agenticApp, activateView, onOpenSession, onOpenLinkedSession, onInspect, setStatus } = options;
  const view = document.querySelector("#work-graph-view");
  const workspace = view.querySelector(".work-graph-workspace");
  const canvas = document.querySelector("#work-graph-canvas");
  const inspector = document.querySelector("#work-graph-inspector");
  const initiativeList = document.querySelector("#initiative-list");
  const attentionList = document.querySelector("#work-graph-attention-list");
  const title = document.querySelector("#work-graph-title");
  const meta = document.querySelector("#work-graph-meta");
  const createForm = document.querySelector("#initiative-form");
  const titleInput = document.querySelector("#initiative-title-input");
  const outcomeInput = document.querySelector("#initiative-outcome-input");
  let initiatives = [];
  let current = null;
  let selectedNodeId = null;
  let active = false;

  // A selection writes view state, which also advances the revision for the next action.
  async function interact(operation) {
    if (view.getAttribute("aria-busy") === "true") return;
    view.setAttribute("aria-busy", "true");
    workspace.inert = true;
    const error = view.querySelector("[role=alert]");
    if (error) error.textContent = "";
    try {
      await operation();
    } catch (error) {
      setStatus("Error", error?.message || String(error));
    } finally {
      workspace.inert = false;
      view.removeAttribute("aria-busy");
    }
  }

  async function refreshList() {
    const result = await agenticApp.queryWorkGraph({ type: "list" });
    initiatives = result.initiatives || [];
    initiativeList.innerHTML = initiatives.length ? initiatives.map((initiative) => `<button type="button" class="initiative-tab ${current?.initiative?.id === initiative.id ? "active" : ""}" data-initiative-id="${escapeHtml(initiative.id)}"><strong>${escapeHtml(initiative.title)}</strong><span>${escapeHtml(initiative.status)} · ${initiative.attentionCount} attention</span></button>`).join("") : '<p class="status-meta">No initiatives yet.</p>';
  }

  function renderCurrent() {
    if (!current) {
      title.textContent = "Work Graph";
      meta.textContent = "Create or select an outcome-focused Initiative.";
      canvas.innerHTML = '<p class="work-graph-empty">No Initiative selected.</p>';
      inspector.innerHTML = renderWorkGraphInspector(null, null);
      attentionList.innerHTML = '<p class="status-meta">No attention items.</p>';
      return;
    }
    title.textContent = current.initiative.title;
    meta.textContent = `${current.initiative.desiredOutcome} · revision ${current.initiative.revision}`;
    canvas.innerHTML = renderWorkGraphCanvas(current.projection, selectedNodeId);
    attentionList.innerHTML = current.projection.attention?.length ? current.projection.attention.map((item) => `<button type="button" class="work-graph-attention" ${item.nodeId ? `data-work-node-id="${escapeHtml(item.nodeId)}"` : ""}><strong>${escapeHtml(item.label)}</strong><span>${escapeHtml(item.priority)}</span></button>`).join("") : '<p class="status-meta">Nothing currently needs attention.</p>';
  }

  async function selectNode(nodeId) {
    if (!current || !nodeId) return;
    const selectionChanged = current.initiative.viewState?.selectedNodeId !== nodeId;
    const next = await agenticApp.queryWorkGraph({ type: "inspect", initiativeId: current.initiative.id, nodeId });
    if (selectionChanged) {
      const result = await agenticApp.dispatchWorkGraph({ type: "updateViewState", initiativeId: next.initiative.id, expectedRevision: next.initiative.revision, viewState: { selectedNodeId: nodeId } });
      next.initiative = result.initiative;
      next.projection = result.projection;
    }
    current = next;
    selectedNodeId = nodeId;
    renderCurrent();
    inspector.innerHTML = renderWorkGraphInspector(current.inspector, current.initiative);
    if (onInspect) {
      const links = inspector.querySelector(".work-graph-session-links");
      if (links) await onInspect(links, current, interact, () => showInitiative(current.initiative.id));
    }
  }

  async function showInitiative(initiativeId) {
    current = await agenticApp.queryWorkGraph({ type: "initiative", initiativeId });
    selectedNodeId = current.initiative.viewState?.selectedNodeId || current.projection.nodes[0]?.id || null;
    await refreshList();
    renderCurrent();
    if (selectedNodeId) await selectNode(selectedNodeId);
  }

  async function show(initiativeId = null) {
    active = true;
    view.classList.remove("hidden");
    activateView();
    await refreshList();
    const target = initiativeId || current?.initiative?.id || initiatives[0]?.id;
    if (target) await showInitiative(target);
    else renderCurrent();
  }

  function hide() {
    active = false;
    view.classList.add("hidden");
  }

  async function applyAction(actionId) {
    if (!current?.inspector?.node) return;
    const node = current.inspector.node;
    let input = {};
    if (actionId === "session.start" || actionId === "explore.assess-opportunity") {
      input.purpose = inspector.querySelector("[data-work-session-purpose]")?.value.trim() || `Work on ${node.title}`;
    } else if (actionId === "delivery.configure") {
      input.capabilities = [...inspector.querySelectorAll(".work-graph-capabilities input:checked")].map((control) => control.value);
    } else if (/^explore\.add-/u.test(actionId)) {
      const actionTitle = inspector.querySelector("[data-work-action-title]")?.value.trim();
      if (!actionTitle) return setStatus("Error", "Enter a title for this action.");
      input = { title: actionTitle, summary: inspector.querySelector("[data-work-action-summary]")?.value.trim() || "" };
    } else if (actionId === "explore.record-risk") {
      input = {
        dimension: inspector.querySelector("[data-work-risk-dimension]")?.value || "value",
        level: inspector.querySelector("[data-work-risk-level]")?.value || "medium",
        assessment: inspector.querySelector("[data-work-action-summary]")?.value.trim() || "",
      };
    } else if (actionId === "explore.form-bet") {
      const measures = inspector.querySelector("[data-work-success-measures]")?.value || "";
      input = {
        title: inspector.querySelector("[data-work-action-title]")?.value.trim() || "",
        targetCustomer: inspector.querySelector("[data-work-target-customer]")?.value.trim() || "",
        rationale: inspector.querySelector("[data-work-action-summary]")?.value.trim() || "",
        successMeasures: String(measures).split(";").map((measure) => measure.trim()).filter(Boolean),
        acceptedUncertainty: inspector.querySelector("[data-work-accepted-uncertainty]")?.value.trim() || "",
      };
    }
    const result = await agenticApp.dispatchWorkGraph({ type: "applyAction", actionId, initiativeId: current.initiative.id, nodeId: node.id, expectedRevision: current.initiative.revision, input });
    current = { initiative: result.initiative, projection: result.projection, inspector: null };
    if (result.session && onOpenSession) await onOpenSession(result.session, { initiativeId: current.initiative.id, nodeId: node.id });
    else await selectNode(node.id);
    await refreshList();
  }

  initiativeList.addEventListener("click", (event) => {
    const button = event.target.closest("[data-initiative-id]");
    if (button) void interact(() => showInitiative(button.dataset.initiativeId));
  });
  canvas.addEventListener("click", (event) => {
    const button = event.target.closest("[data-work-node-id]");
    if (button) void interact(() => selectNode(button.dataset.workNodeId));
  });
  attentionList.addEventListener("click", (event) => {
    const button = event.target.closest("[data-work-node-id]");
    if (button) void interact(() => selectNode(button.dataset.workNodeId));
  });
  inspector.addEventListener("click", (event) => {
    const action = event.target.closest("[data-work-action]");
    if (action) void interact(() => applyAction(action.dataset.workAction));
    const session = event.target.closest("[data-session-id]");
    if (session && onOpenLinkedSession) void interact(() => onOpenLinkedSession(session.dataset.sessionId, { initiativeId: current.initiative.id, nodeId: selectedNodeId }));
  });
  createForm.addEventListener("submit", (event) => {
    event.preventDefault();
    void interact(async () => {
      const result = await agenticApp.dispatchWorkGraph({ type: "createInitiative", input: { title: titleInput.value, desiredOutcome: outcomeInput.value } });
      createForm.reset();
      await showInitiative(result.initiative.id);
    });
  });
  agenticApp.onWorkGraphChanged?.((event) => {
    if (active && current?.initiative?.id === event.initiativeId) void showInitiative(event.initiativeId);
    else void refreshList();
  });

  return { hide, isActive: () => active, refreshList, show: (id = null) => interact(() => show(id)), showInitiative };
}

export { createWorkGraphView, renderWorkGraphCanvas, renderWorkGraphInspector };
