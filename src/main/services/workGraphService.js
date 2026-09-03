const { randomUUID } = require("crypto");
const {
  DELIVERY_CAPABILITIES,
  RISK_DIMENSIONS,
  createDefaultWorkflowModules,
} = require("./workGraphModules");

const REGIONS = Object.freeze([
  { id: "explore", title: "Explore", order: 1 },
  { id: "deliver", title: "Deliver", order: 2 },
]);

const EDGE_RELATIONS = new Set([
  "informs",
  "requires",
  "contains",
  "produces",
  "supports",
  "contradicts",
  "tests",
  "supersedes",
]);

function clone(value) {
  return value == null ? value : JSON.parse(JSON.stringify(value));
}

function assertText(value, label) {
  const text = String(value || "").trim();
  if (!text) throw new Error(`${label} is required.`);
  return text;
}

function extractOpportunityProposal(output) {
  const marker = "WORK_GRAPH_PROPOSAL:";
  const text = String(output || "");
  let searchFrom = 0;
  let proposal = null;
  let sawMarker = false;
  while (searchFrom < text.length) {
    const markerIndex = text.indexOf(marker, searchFrom);
    if (markerIndex < 0) break;
    sawMarker = true;
    const candidateText = text.slice(markerIndex + marker.length);
    const jsonStart = candidateText.indexOf("{");
    let jsonEnd = -1;
    let depth = 0;
    let inString = false;
    let escaped = false;
    for (let index = jsonStart; index >= 0 && index < candidateText.length; index += 1) {
      const character = candidateText[index];
      if (escaped) escaped = false;
      else if (character === "\\" && inString) escaped = true;
      else if (character === '"') inString = !inString;
      else if (!inString && character === "{") depth += 1;
      else if (!inString && character === "}" && --depth === 0) { jsonEnd = index + 1; break; }
    }
    if (jsonStart >= 0 && jsonEnd >= 0) {
      try {
        const parsed = JSON.parse(candidateText.slice(jsonStart, jsonEnd));
        if (String(parsed.desiredOutcome || "").trim() && String(parsed.targetCustomer || "").trim()) proposal = parsed;
      } catch {
        // Continue looking for a later valid proposal in the terminal transcript.
      }
    }
    searchFrom = markerIndex + marker.length;
  }
  return { proposal, sawMarker };
}

function createWorkGraphService({
  initiatives = new Map(),
  workflowModules = createDefaultWorkflowModules(),
  idFactory = randomUUID,
  now = () => new Date().toISOString(),
  onChanged = () => {},
  sessionService = null,
  workerProviderRegistry = null,
  defaultDirectory = process.cwd(),
} = {}) {
  const listeners = new Set();

  function publish(event) {
    const payload = clone(event);
    onChanged(payload);
    for (const listener of listeners) listener(payload);
  }

  function requireInitiative(initiativeId) {
    const initiative = initiatives.get(initiativeId);
    if (!initiative) throw new Error("Initiative not found.");
    return initiative;
  }

  function requireRevision(initiative, expectedRevision) {
    if (expectedRevision == null) return;
    if (Number(expectedRevision) !== initiative.revision) {
      throw new Error(`Initiative changed from revision ${expectedRevision} to ${initiative.revision}. Refresh before applying this action.`);
    }
  }

  function moduleForNode(initiative, node) {
    const instance = initiative.modules.find((candidate) => candidate.id === node.moduleId);
    const module = instance && workflowModules.get(instance.kind);
    if (!instance || !module) throw new Error("Workflow Module is unavailable.");
    return { instance, module };
  }

  function project(initiative) {
    return {
      id: initiative.id,
      revision: initiative.revision,
      regions: REGIONS.map((region) => ({
        ...region,
        modules: initiative.modules.filter((module) => module.region === region.id).map((module) => module.id),
      })),
      nodes: initiative.nodes.map((node) => ({
        id: node.id,
        moduleId: node.moduleId,
        kind: node.kind,
        title: node.title,
        summary: node.summary || "",
        state: node.state,
        capability: node.capability,
        parentId: node.parentId || null,
        revision: node.revision,
        sessionCount: initiative.sessionLinks.filter((link) => link.nodeId === node.id).length,
      })),
      edges: clone(initiative.edges),
      attention: attentionItems(initiative),
      viewState: clone(initiative.viewState),
    };
  }

  function attentionItems(initiative) {
    const items = [];
    for (const dimension of RISK_DIMENSIONS) {
      const risk = initiative.risks?.[dimension];
      if (!risk?.assessment) {
        items.push({ id: `risk:${dimension}`, kind: "unassessed-risk", priority: "learning", label: `Assess ${dimension} risk` });
      } else if (risk.level === "high") {
        items.push({ id: `risk:${dimension}`, kind: "high-risk", priority: "action", label: `High ${dimension} risk`, nodeId: risk.nodeId || null });
      }
    }
    for (const proposal of initiative.proposals || []) {
      if (proposal.status === "pending") items.push({ id: proposal.id, kind: "contribution-proposal", priority: "action", label: proposal.title, nodeId: proposal.nodeId });
    }
    return items;
  }

  function inspect(initiative, nodeId) {
    const node = initiative.nodes.find((candidate) => candidate.id === nodeId);
    if (!node) throw new Error("Work Graph node not found.");
    const { module } = moduleForNode(initiative, node);
    const moduleInspection = module.inspect({ initiative: clone(initiative), node: clone(node) });
    return {
      node: clone(node),
      ...moduleInspection,
      inputs: initiative.edges.filter((edge) => edge.to === node.id).map((edge) => clone(edge)),
      outputs: initiative.edges.filter((edge) => edge.from === node.id).map((edge) => clone(edge)),
      sessions: initiative.sessionLinks.filter((link) => link.nodeId === node.id).map((link) => clone(link)),
      proposals: (initiative.proposals || []).filter((proposal) => proposal.nodeId === node.id).map((proposal) => clone(proposal)),
      history: initiative.events.filter((event) => event.nodeId === node.id).map((event) => clone(event)),
    };
  }

  function query(request = {}) {
    if (request.type === "list") {
      return {
        initiatives: [...initiatives.values()]
          .filter((initiative) => request.includeArchived || initiative.status !== "archived")
          .map((initiative) => ({
            id: initiative.id,
            title: initiative.title,
            desiredOutcome: initiative.desiredOutcome,
            status: initiative.status,
            revision: initiative.revision,
            attentionCount: attentionItems(initiative).length,
            updatedAt: initiative.updatedAt,
          })),
      };
    }
    const initiative = requireInitiative(request.initiativeId);
    if (request.type === "inspect") {
      return { initiative: clone(initiative), projection: project(initiative), inspector: inspect(initiative, request.nodeId) };
    }
    return { initiative: clone(initiative), projection: project(initiative) };
  }

  function recordEvent(initiative, message, nodeId = null, detail = null) {
    initiative.events.push({ id: idFactory(), at: now(), message, nodeId, detail });
  }

  function saveMutation(initiative, message, nodeId = null, detail = null) {
    initiative.revision += 1;
    initiative.updatedAt = now();
    recordEvent(initiative, message, nodeId, detail);
    initiatives.set(initiative.id, initiative);
    const event = { type: "initiative-changed", initiativeId: initiative.id, revision: initiative.revision, nodeId };
    publish(event);
    return { initiative: clone(initiative), projection: project(initiative), event };
  }

  function createInitiative(input = {}) {
    const id = idFactory();
    const createdAt = now();
    const exploreModuleId = idFactory();
    const deliveryModuleId = idFactory();
    const outcomeNodeId = idFactory();
    const deliveryNodeId = idFactory();
    const initiative = {
      id,
      title: assertText(input.title, "Initiative title"),
      desiredOutcome: assertText(input.desiredOutcome, "Desired outcome"),
      status: "active",
      revision: 0,
      repositories: Array.isArray(input.repositories) ? clone(input.repositories) : [],
      modules: [
        { id: exploreModuleId, kind: "explore", version: 1, region: "explore", rootNodeId: outcomeNodeId, config: {} },
        { id: deliveryModuleId, kind: "managed-delivery", version: 1, region: "deliver", rootNodeId: deliveryNodeId, config: {} },
      ],
      nodes: [
        { id: outcomeNodeId, moduleId: exploreModuleId, kind: "outcome", capability: "decide", title: "Desired outcome", summary: assertText(input.desiredOutcome, "Desired outcome"), state: "active", revision: 1, data: { desiredOutcome: assertText(input.desiredOutcome, "Desired outcome") }, createdAt, updatedAt: createdAt },
        { id: deliveryNodeId, moduleId: deliveryModuleId, kind: "delivery", capability: "container", title: "Managed Delivery", summary: "Choose only the delivery capabilities this outcome needs.", state: "not_started", revision: 1, data: { capabilities: ["implement", "verify"], repositoryScopes: [] }, createdAt, updatedAt: createdAt },
      ],
      edges: [],
      risks: {},
      proposals: [],
      sessionLinks: [],
      events: [],
      viewState: { selectedNodeId: outcomeNodeId, expandedNodeIds: [], zoom: 1, pan: { x: 0, y: 0 } },
      migration: null,
      createdAt,
      updatedAt: createdAt,
    };
    initiatives.set(id, initiative);
    return saveMutation(initiative, "Initiative created around a desired outcome.", outcomeNodeId);
  }

  function addNode(initiative, command) {
    const parent = initiative.nodes.find((node) => node.id === command.nodeId);
    if (!parent) throw new Error("Parent node not found.");
    const kind = String(command.input?.kind || command.actionId?.replace(/^explore\.add-/u, "") || "note");
    const node = {
      id: idFactory(),
      moduleId: parent.moduleId,
      kind,
      capability: kind === "decision" ? "decide" : kind === "evidence" ? "author" : "discuss",
      title: assertText(command.input?.title, "Node title"),
      summary: String(command.input?.summary || "").trim(),
      state: "active",
      revision: 1,
      data: clone(command.input?.data || {}),
      createdAt: now(),
      updatedAt: now(),
    };
    initiative.nodes.push(node);
    initiative.edges.push({ id: idFactory(), from: parent.id, to: node.id, relation: "informs" });
    return saveMutation(initiative, `${node.title} added to Explore.`, node.id);
  }

  function configureDelivery(initiative, command) {
    const node = initiative.nodes.find((candidate) => candidate.id === command.nodeId && candidate.kind === "delivery");
    if (!node) throw new Error("Managed Delivery node not found.");
    const requested = [...new Set((command.input?.capabilities || []).map(String))];
    const unknown = requested.filter((item) => !DELIVERY_CAPABILITIES.includes(item));
    if (unknown.length) throw new Error(`Unknown delivery capability: ${unknown.join(", ")}.`);
    for (const required of ["implement", "verify"]) {
      if (!requested.includes(required)) throw new Error(`${required} is required for automatic delivery changes.`);
    }
    node.data.capabilities = DELIVERY_CAPABILITIES.filter((item) => requested.includes(item));
    const selected = new Set(node.data.capabilities);
    const priorChildren = initiative.nodes.filter((candidate) => candidate.parentId === node.id && candidate.data?.deliveryCapability);
    const removedIds = new Set(priorChildren.filter((candidate) => !selected.has(candidate.data.deliveryCapability)).map((candidate) => candidate.id));
    if (removedIds.size) {
      initiative.nodes = initiative.nodes.filter((candidate) => !removedIds.has(candidate.id));
      initiative.edges = initiative.edges.filter((edge) => !removedIds.has(edge.from) && !removedIds.has(edge.to));
    }
    const capabilityKind = {
      shape: "author",
      spec: "author",
      tickets: "author",
      implement: "execute",
      verify: "verify",
      accept: "decide",
    };
    const children = [];
    for (const capability of node.data.capabilities) {
      let child = initiative.nodes.find((candidate) => candidate.parentId === node.id && candidate.data?.deliveryCapability === capability);
      if (!child) {
        const createdAt = now();
        child = {
          id: idFactory(),
          moduleId: node.moduleId,
          parentId: node.id,
          kind: capability,
          capability: capabilityKind[capability],
          title: capability[0].toUpperCase() + capability.slice(1),
          summary: `${capability} work for ${initiative.title}.`,
          state: "not_started",
          revision: 1,
          data: { deliveryCapability: capability },
          createdAt,
          updatedAt: createdAt,
        };
        initiative.nodes.push(child);
      }
      children.push(child);
    }
    for (let index = 0; index < children.length; index += 1) {
      if (children[index].state === "completed") continue;
      children[index].state = index === 0 || children[index - 1].state === "completed"
        ? "ready"
        : "blocked";
    }
    initiative.edges = initiative.edges.filter((edge) => !(edge.data?.deliverySequenceFor === node.id));
    for (let index = 1; index < children.length; index += 1) {
      initiative.edges.push({ id: idFactory(), from: children[index - 1].id, to: children[index].id, relation: "requires", data: { deliverySequenceFor: node.id } });
    }
    node.revision += 1;
    node.updatedAt = now();
    return saveMutation(initiative, `Delivery path configured: ${node.data.capabilities.join(" -> ")}.`, node.id);
  }
  function formProductBet(initiative, command) {
    const source = initiative.nodes.find((node) => node.id === command.nodeId);
    if (!source) throw new Error("Explore source node not found.");
    const delivery = initiative.nodes.find((node) => node.kind === "delivery");
    if (!delivery) throw new Error("Managed Delivery node not found.");
    const input = command.input || {};
    const createdAt = now();
    const bet = {
      id: idFactory(),
      moduleId: source.moduleId,
      kind: "product-bet",
      capability: "decide",
      title: assertText(input.title, "Product Bet title"),
      summary: assertText(input.rationale, "Product Bet rationale"),
      state: "ready",
      revision: 1,
      data: {
        targetCustomer: assertText(input.targetCustomer, "Target customer"),
        rationale: assertText(input.rationale, "Product Bet rationale"),
        successMeasures: (input.successMeasures || []).map((item) => String(item).trim()).filter(Boolean),
        acceptedUncertainty: String(input.acceptedUncertainty || "").trim(),
        sourceRevision: initiative.revision,
        riskSnapshot: clone(initiative.risks),
      },
      createdAt,
      updatedAt: createdAt,
    };
    if (!bet.data.successMeasures.length) throw new Error("At least one success measure is required.");
    initiative.nodes.push(bet);
    initiative.edges.push({ id: idFactory(), from: source.id, to: bet.id, relation: "produces" });
    initiative.edges.push({ id: idFactory(), from: bet.id, to: delivery.id, relation: "informs" });
    delivery.data.productBetNodeId = bet.id;
    delivery.state = "ready";
    delivery.revision += 1;
    delivery.updatedAt = createdAt;
    return saveMutation(initiative, "Product Bet formed and handed to Managed Delivery.", bet.id);
  }

  function startNodeSession(initiative, command) {
    if (!sessionService || !workerProviderRegistry) {
      throw new Error("Node sessions are unavailable because the session runtime is not configured.");
    }
    const node = initiative.nodes.find((candidate) => candidate.id === command.nodeId);
    if (!node) throw new Error("Work Graph node not found.");
    const isOpportunityAssessment = command.actionId === "explore.assess-opportunity";
    const purpose = String(command.input?.purpose || `Work on ${node.title}`).trim();
    const role = node.capability === "execute" ? "implementer" : node.capability === "verify" ? "verifier" : "planner";
    const launch = workerProviderRegistry.buildInteractiveLaunch({
      role,
      selection: command.input?.routing || {},
    });
    const cwd = command.input?.cwd
      || node.data?.repositoryPath
      || initiative.repositories.find((repository) => repository.path)?.path
      || defaultDirectory;
    const prompt = [
      `You are contributing to the outcome-focused Initiative: ${initiative.title}.`,
      `Desired outcome: ${initiative.desiredOutcome}`,
      `Selected node: ${node.title} (${node.kind})`,
      `Purpose: ${purpose}`,
      "Use the relevant repository and graph context, make uncertainty explicit, and finish with a concise proposed contribution for human review.",
      ...(isOpportunityAssessment ? [
        "Assess this product opportunity collaboratively. Help clarify the objective, desired outcome, target customer, and problem without assuming the initial framing is correct.",
        "Keep evidence, assumptions, unknowns, and risks distinct. Seek confirming and disconfirming evidence, and identify the smallest useful discovery moves. Do not move into solution specification or a Product Bet unless the evidence supports it.",
        "Finish with exactly one single-line proposal prefixed WORK_GRAPH_PROPOSAL:. Follow the prefix with a JSON object containing desiredOutcome, targetCustomer, evidence, assumptions, unknowns, and experiments. Evidence, assumptions, and experiments contain title and summary. Do not copy placeholder values.",
        "The proposal is reviewable and will not change the graph until the user accepts it.",
      ] : []),
    ].join("\n\n");
    const session = sessionService.startSession({
      label: `${node.title}: ${initiative.title}`.slice(0, 120),
      command: launch.command,
      argsArray: launch.args,
      cols: 120,
      rows: 36,
    }, cwd);
    node.state = "active";
    const link = { nodeId: node.id, sessionId: session.id, role, actionId: command.actionId, promptRevision: initiative.revision, contributionState: "active", linkedAt: now() };
    initiative.sessionLinks.push(link);
    try {
      sessionService.writeToSession(session.id, `${prompt}\r`);
    } catch (error) {
      initiative.sessionLinks = initiative.sessionLinks.filter((candidate) => candidate !== link);
      sessionService.stopSessionById?.(session.id);
      throw error;
    }
    const saved = saveMutation(initiative, "Node session created, linked, and prompted.", node.id, { sessionId: session.id, role });
    return { ...saved, session: clone(session), prompt };
  }

  function recordSessionExit(initiative, command) {
    const link = initiative.sessionLinks.find((candidate) => candidate.sessionId === command.sessionId);
    if (!link) return { initiative: clone(initiative), projection: project(initiative), event: null };
    const node = initiative.nodes.find((candidate) => candidate.id === link.nodeId);
    if (!node) throw new Error("Linked Work Graph node not found.");
    if (!command.stoppedByUser && Number(command.exitCode) === 0 && link.actionId === "explore.assess-opportunity") {
      const extracted = extractOpportunityProposal(command.output);
      if (!extracted.sawMarker) {
        link.contributionState = "failed";
        node.state = "blocked";
        return saveMutation(initiative, "Opportunity assessment ended without a contribution proposal.", node.id, { sessionId: link.sessionId });
      }
      const changes = extracted.proposal;
      if (!changes) { link.contributionState = "failed"; node.state = "blocked"; return saveMutation(initiative, "Opportunity assessment returned an invalid contribution proposal.", node.id, { sessionId: link.sessionId }); }
      const proposal = {
        id: idFactory(), nodeId: node.id, sessionId: link.sessionId, kind: "opportunity-assessment",
        title: "Opportunity assessment", status: "pending", changes: clone(changes), createdAt: now(),
      };
      initiative.proposals.push(proposal);
      link.contributionState = "review_required";
      node.state = "review_required";
      return saveMutation(initiative, "Opportunity assessment proposal is ready for review.", node.id, { sessionId: link.sessionId, proposalId: proposal.id });
    }
    if (command.stoppedByUser) {
      link.contributionState = "cancelled";
      node.state = "ready";
      return saveMutation(initiative, "Node session stopped without a contribution.", node.id, { sessionId: link.sessionId });
    }
    if (Number(command.exitCode) !== 0) {
      link.contributionState = "failed";
      node.state = "blocked";
      return saveMutation(initiative, `Node session failed with exit code ${command.exitCode}.`, node.id, { sessionId: link.sessionId });
    }
    link.contributionState = "review_required";
    node.state = "review_required";
    return saveMutation(initiative, "Agent contribution is ready for review.", node.id, { sessionId: link.sessionId });
  }

  function acceptSessionContribution(initiative, command) {
    const node = initiative.nodes.find((candidate) => candidate.id === command.nodeId);
    if (!node) throw new Error("Work Graph node not found.");
    const link = [...initiative.sessionLinks].reverse().find((candidate) => candidate.nodeId === node.id && candidate.contributionState === "review_required");
    if (!link) throw new Error("No agent contribution is ready for acceptance.");
    link.contributionState = "accepted";
    node.state = "completed";
    const nextEdge = initiative.edges.find((edge) => edge.from === node.id && edge.relation === "requires" && edge.data?.deliverySequenceFor);
    const nextNode = nextEdge && initiative.nodes.find((candidate) => candidate.id === nextEdge.to);
    if (nextNode && nextNode.state !== "completed") nextNode.state = "ready";
    const parent = node.parentId && initiative.nodes.find((candidate) => candidate.id === node.parentId);
    if (parent) {
      const children = initiative.nodes.filter((candidate) => candidate.parentId === parent.id && candidate.data?.deliveryCapability);
      if (children.length && children.every((candidate) => candidate.state === "completed")) parent.state = "completed";
    }
    return saveMutation(initiative, "Agent contribution accepted.", node.id, { sessionId: link.sessionId });
  }

  function acceptOpportunityProposal(initiative, command) {
    const node = initiative.nodes.find((candidate) => candidate.id === command.nodeId && candidate.kind === "outcome");
    if (!node) throw new Error("Desired Outcome node not found.");
    const proposal = [...initiative.proposals].reverse().find((candidate) => candidate.nodeId === node.id && candidate.kind === "opportunity-assessment" && candidate.status === "pending");
    if (!proposal) throw new Error("No opportunity assessment proposal is ready for acceptance.");
    const changes = proposal.changes || {};
    const desiredOutcome = assertText(changes.desiredOutcome, "Proposed desired outcome");
    initiative.desiredOutcome = desiredOutcome;
    node.summary = desiredOutcome;
    node.data.desiredOutcome = desiredOutcome;
    node.data.targetCustomer = assertText(changes.targetCustomer, "Proposed target customer");
    node.data.unknowns = (changes.unknowns || []).map((item) => String(item).trim()).filter(Boolean);
    for (const [kind, items] of [["evidence", changes.evidence], ["assumption", changes.assumptions], ["experiment", changes.experiments]]) {
      for (const item of items || []) {
        const createdAt = now();
        const child = {
          id: idFactory(), moduleId: node.moduleId, kind, capability: kind === "evidence" ? "author" : "discuss",
          title: assertText(item.title, `Proposed ${kind} title`), summary: String(item.summary || "").trim(),
          state: "active", revision: 1, data: {}, createdAt, updatedAt: createdAt,
        };
        initiative.nodes.push(child);
        initiative.edges.push({ id: idFactory(), from: node.id, to: child.id, relation: kind === "evidence" ? "supports" : kind === "experiment" ? "tests" : "informs" });
      }
    }
    proposal.status = "accepted";
    proposal.acceptedAt = now();
    const link = initiative.sessionLinks.find((candidate) => candidate.sessionId === proposal.sessionId);
    if (link) link.contributionState = "accepted";
    node.state = "active";
    node.revision += 1;
    node.updatedAt = now();
    return saveMutation(initiative, "Opportunity assessment proposal accepted into the Work Graph.", node.id, { proposalId: proposal.id });
  }

  function dispatch(command = {}) {
    if (command.type === "createInitiative") return createInitiative(command.input);
    const initiative = requireInitiative(command.initiativeId);
    requireRevision(initiative, command.expectedRevision);
    if (command.type === "recordSessionExit") return recordSessionExit(initiative, command);
    if (command.type === "applyAction" && command.actionId === "session.accept") return acceptSessionContribution(initiative, command);
    if (command.type === "applyAction" && command.actionId === "explore.accept-proposal") return acceptOpportunityProposal(initiative, command);
    if (command.type === "applyAction" && command.actionId === "explore.assess-opportunity") return startNodeSession(initiative, command);
    if (command.type === "applyAction" && command.actionId === "session.start") return startNodeSession(initiative, command);
    if (command.type === "applyAction" && /^explore\.add-/u.test(command.actionId || "")) return addNode(initiative, command);
    if (command.type === "applyAction" && command.actionId === "explore.record-risk") {
      const dimension = String(command.input?.dimension || "");
      if (!RISK_DIMENSIONS.includes(dimension)) throw new Error("Risk dimension must be value, usability, feasibility, or viability.");
      const level = String(command.input?.level || "");
      if (!["low", "medium", "high"].includes(level)) throw new Error("Risk level must be low, medium, or high.");
      initiative.risks[dimension] = { level, assessment: assertText(command.input?.assessment, "Risk assessment"), nodeId: command.nodeId, updatedAt: now() };
      return saveMutation(initiative, `${dimension} risk assessed as ${level}.`, command.nodeId);
    }
    if (command.type === "applyAction" && command.actionId === "delivery.configure") return configureDelivery(initiative, command);
    if (command.type === "applyAction" && command.actionId === "explore.form-bet") return formProductBet(initiative, command);
    if (command.type === "linkSession") {
      if (!initiative.nodes.some((node) => node.id === command.nodeId)) throw new Error("Work Graph node not found.");
      const existing = initiative.sessionLinks.find((link) => link.sessionId === command.sessionId && link.nodeId === command.nodeId);
      if (existing) return { initiative: clone(initiative), projection: project(initiative), event: null };
      initiative.sessionLinks.push({ nodeId: command.nodeId, sessionId: assertText(command.sessionId, "Session"), role: String(command.role || "contributor"), promptRevision: command.promptRevision || null, contributionState: "active", linkedAt: now() });
      return saveMutation(initiative, "Session linked to Work Graph node.", command.nodeId);
    }
    if (command.type === "updateViewState") {
      initiative.viewState = { ...initiative.viewState, ...clone(command.viewState || {}) };
      return saveMutation(initiative, "Work Graph view state updated.");
    }
    if (command.type === "archiveInitiative") {
      initiative.status = "archived";
      return saveMutation(initiative, "Initiative archived.");
    }
    throw new Error(`Unsupported Work Graph command '${command.type || "unknown"}'.`);
  }

  function subscribe(listener) {
    if (typeof listener !== "function") throw new Error("Work Graph listener must be a function.");
    listeners.add(listener);
    return () => listeners.delete(listener);
  }

  return { dispatch, query, subscribe, initiatives };
}

module.exports = {
  EDGE_RELATIONS,
  REGIONS,
  createWorkGraphService,
};
