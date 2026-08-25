const PHASES = Object.freeze(["shape", "spec", "tickets", "implement", "accept"]);

function phaseState(run, phase) {
  const current = Math.max(0, PHASES.indexOf(run.phase));
  const index = PHASES.indexOf(phase);
  if (index < current) return "completed";
  if (index > current) return "not_started";
  if (["completed", "archived"].includes(run.status)) return "completed";
  if (["cancelled", "failed", "integration_blocked", "integration_conflicts"].includes(run.status)) return "blocked";
  if (/approval|required|review|confirmation/u.test(String(run.status))) return "waiting";
  return "active";
}

function capabilityForPhase(phase) {
  return {
    shape: "discuss",
    spec: "author",
    tickets: "author",
    implement: "execute",
    accept: "decide",
  }[phase];
}

function createManagedRunWorkGraphAdapter({ initiatives, now = () => new Date().toISOString() }) {
  function importRun(run) {
    if (!run?.id) throw new Error("Managed Run migration requires a run identifier.");
    const initiativeId = `managed-run:${run.id}`;
    const existing = initiatives.get(initiativeId);
    const importedAt = now();
    const exploreModuleId = `legacy:${run.id}:explore-module`;
    const deliveryModuleId = `legacy:${run.id}:delivery-module`;
    const outcomeNodeId = `legacy:${run.id}:outcome`;
    const deliveryNodeId = `legacy:${run.id}:delivery`;
    const nodes = [
      {
        id: outcomeNodeId,
        moduleId: exploreModuleId,
        kind: "outcome",
        capability: "decide",
        title: "Desired outcome",
        summary: "Outcome not yet stated",
        state: "waiting",
        revision: 1,
        data: { desiredOutcome: null, migrationNote: "Legacy Shape content was not inferred as confirmed discovery." },
        createdAt: run.createdAt || importedAt,
        updatedAt: run.updatedAt || importedAt,
      },
      {
        id: deliveryNodeId,
        moduleId: deliveryModuleId,
        kind: "delivery",
        capability: "container",
        title: "Managed Delivery",
        summary: "Imported complete Managed Run workflow.",
        state: run.status === "completed" ? "completed" : "active",
        revision: 1,
        data: { capabilities: [...PHASES.slice(0, 4), "verify", "accept"], legacyManagedRunId: run.id },
        createdAt: run.createdAt || importedAt,
        updatedAt: run.updatedAt || importedAt,
      },
      ...PHASES.map((phase) => ({
        id: `legacy:${run.id}:${phase}`,
        moduleId: deliveryModuleId,
        parentId: deliveryNodeId,
        kind: phase,
        capability: capabilityForPhase(phase),
        title: phase[0].toUpperCase() + phase.slice(1),
        summary: phase === "implement" ? "Repository-scoped implementation and verification." : "",
        state: phaseState(run, phase),
        revision: 1,
        data: { legacyManagedRunId: run.id, legacyPhase: phase },
        createdAt: run.createdAt || importedAt,
        updatedAt: run.updatedAt || importedAt,
      })),
      ...(run.tasks || []).map((task) => ({
        id: `legacy:${run.id}:ticket:${task.id}`,
        moduleId: deliveryModuleId,
        parentId: `legacy:${run.id}:implement`,
        kind: "delivery-work-unit",
        capability: "execute",
        title: task.title || task.id,
        summary: task.objective || "",
        state: task.status === "succeeded" ? "completed"
          : ["failed", "blocked", "human_decision_required"].includes(task.status) ? "blocked"
            : ["running", "implementing", "verifying"].includes(task.status) ? "active" : "not_started",
        revision: 1,
        data: { legacyManagedRunId: run.id, legacyTaskId: task.id, repositoryPath: run.repoPath || run.sourceRepoPath || null },
        createdAt: run.createdAt || importedAt,
        updatedAt: run.updatedAt || importedAt,
      })),
    ];
    const edges = [
      { id: `legacy:${run.id}:edge:outcome-delivery`, from: outcomeNodeId, to: deliveryNodeId, relation: "informs" },
      ...PHASES.map((phase, index) => ({
        id: `legacy:${run.id}:edge:${phase}`,
        from: index ? `legacy:${run.id}:${PHASES[index - 1]}` : deliveryNodeId,
        to: `legacy:${run.id}:${phase}`,
        relation: index ? "requires" : "contains",
      })),
      ...(run.tasks || []).flatMap((task) => {
        const dependencies = task.dependencies?.length ? task.dependencies : [];
        return dependencies.length
          ? dependencies.map((dependency) => ({
            id: `legacy:${run.id}:edge:ticket:${dependency}:${task.id}`,
            from: `legacy:${run.id}:ticket:${dependency}`,
            to: `legacy:${run.id}:ticket:${task.id}`,
            relation: "requires",
          }))
          : [{ id: `legacy:${run.id}:edge:ticket:${task.id}`, from: `legacy:${run.id}:implement`, to: `legacy:${run.id}:ticket:${task.id}`, relation: "contains" }];
      }),
    ];
    const sessionLinks = [
      ["shapeSessionId", "shape"],
      ["specSessionId", "spec"],
      ["ticketsSessionId", "tickets"],
    ].filter(([field]) => run[field]).map(([field, phase]) => ({
      nodeId: `legacy:${run.id}:${phase}`,
      sessionId: run[field],
      role: phase,
      promptRevision: null,
      contributionState: "accepted",
      linkedAt: importedAt,
    }));
    const initiative = {
      id: initiativeId,
      title: run.title || "Imported Managed Run",
      desiredOutcome: "Outcome not yet stated",
      status: run.archived ? "archived" : run.status === "completed" ? "completed" : "active",
      revision: existing?.revision || 1,
      repositories: [{ id: `legacy:${run.id}:repository`, path: run.sourceRepoPath || run.repoPath || "", role: "delivery" }],
      modules: [
        { id: exploreModuleId, kind: "explore", version: 1, region: "explore", rootNodeId: outcomeNodeId, config: { imported: true } },
        { id: deliveryModuleId, kind: "managed-delivery", version: 1, region: "deliver", rootNodeId: deliveryNodeId, config: { legacyManagedRunId: run.id } },
      ],
      nodes,
      edges,
      risks: {},
      proposals: [],
      sessionLinks,
      events: [{ id: `legacy:${run.id}:migration`, at: importedAt, message: "Managed Run projected into an Initiative without inferring discovery evidence.", nodeId: deliveryNodeId, detail: { legacyManagedRunId: run.id } }],
      viewState: existing?.viewState || { selectedNodeId: `legacy:${run.id}:${run.phase || "shape"}`, expandedNodeIds: [deliveryNodeId], zoom: 1, pan: { x: 0, y: 0 } },
      migration: { legacyManagedRunId: run.id, adapterKind: "managed-run-v1", importedAt },
      createdAt: run.createdAt || existing?.createdAt || importedAt,
      updatedAt: run.updatedAt || importedAt,
    };
    initiatives.set(initiativeId, initiative);
    return initiative;
  }

  function importRuns(runs) {
    return [...runs.values()].map(importRun);
  }

  return { importRun, importRuns };
}

module.exports = { PHASES, createManagedRunWorkGraphAdapter };
