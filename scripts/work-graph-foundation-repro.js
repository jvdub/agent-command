const assert = require("assert");
const fs = require("fs");
const os = require("os");
const path = require("path");
const { createManagedRunWorkGraphAdapter } = require("../src/main/services/managedRunWorkGraphAdapter");
const { createWorkGraphPersistenceService } = require("../src/main/services/workGraphPersistenceService");
const { createWorkGraphService } = require("../src/main/services/workGraphService");

let nextId = 0;
const initiatives = new Map();
const graph = createWorkGraphService({
  initiatives,
  idFactory: () => String(++nextId),
  now: () => "2026-08-20T00:00:00.000Z",
});
const created = graph.dispatch({
  type: "createInitiative",
  input: { title: "Foundation probe", desiredOutcome: "Verify the Work Graph foundation" },
});
const outcome = created.initiative.nodes.find((node) => node.kind === "outcome");
graph.dispatch({
  type: "applyAction",
  initiativeId: created.initiative.id,
  nodeId: outcome.id,
  actionId: "explore.add-evidence",
  expectedRevision: 1,
  input: { title: "Known behavior", summary: "The public interface returns a graph projection." },
});
assert.throws(() => graph.dispatch({
  type: "applyAction",
  initiativeId: created.initiative.id,
  nodeId: outcome.id,
  actionId: "explore.add-assumption",
  expectedRevision: 1,
  input: { title: "Stale" },
}), /changed from revision/i);

const directory = fs.mkdtempSync(path.join(os.tmpdir(), "work-graph-foundation-"));
const afterEvidence = graph.query({ type: "initiative", initiativeId: created.initiative.id });
const betResult = graph.dispatch({
  type: "applyAction",
  initiativeId: created.initiative.id,
  nodeId: outcome.id,
  actionId: "explore.form-bet",
  expectedRevision: afterEvidence.initiative.revision,
  input: {
    title: "Foundation bet",
    targetCustomer: "Product teams",
    rationale: "The graph keeps learning and delivery connected.",
    successMeasures: ["A Product Bet informs delivery"],
    acceptedUncertainty: "Deployment is deferred.",
  },
});
const productBet = betResult.initiative.nodes.find((node) => node.kind === "product-bet");
const delivery = betResult.initiative.nodes.find((node) => node.kind === "delivery");
assert(productBet);
assert.equal(delivery.data.productBetNodeId, productBet.id);
assert(betResult.initiative.edges.some((edge) => edge.from === productBet.id && edge.to === delivery.id && edge.relation === "informs"));

const configured = graph.dispatch({
  type: "applyAction",
  initiativeId: created.initiative.id,
  nodeId: delivery.id,
  actionId: "delivery.configure",
  expectedRevision: betResult.initiative.revision,
  input: { capabilities: ["implement", "verify"] },
});
const deliveryChildren = configured.initiative.nodes.filter((node) => node.parentId === delivery.id);
assert.deepEqual(deliveryChildren.map((node) => node.kind), ["implement", "verify"]);
assert(configured.initiative.edges.some((edge) => edge.from === deliveryChildren[0].id && edge.to === deliveryChildren[1].id && edge.relation === "requires"));

try {
  const app = { getPath: () => directory };
  createWorkGraphPersistenceService({ app, initiatives }).save();
  const restored = new Map();
  assert.deepEqual(createWorkGraphPersistenceService({ app, initiatives: restored }).load(), { loaded: 1, ignored: false });
  assert.equal(restored.size, 1);
} finally {
  fs.rmSync(directory, { recursive: true, force: true });
}

const migrated = new Map();
const adapter = createManagedRunWorkGraphAdapter({ initiatives: migrated, now: () => "2026-08-20T00:00:00.000Z" });
const run = {
  id: "run-1",
  title: "Existing run",
  phase: "implement",
  status: "running",
  shapeSessionId: "shape-session",
  tasks: [{ id: "ticket-1", title: "Ticket", status: "running", dependencies: [] }],
};
const first = adapter.importRun(run);
const second = adapter.importRun(run);
assert.equal(first.id, second.id);
assert.equal(migrated.size, 1);
assert.equal(first.desiredOutcome, "Outcome not yet stated");
assert(first.nodes.some((node) => node.id === "legacy:run-1:ticket:ticket-1"));
assert(!first.nodes.some((node) => ["evidence", "assumption", "decision"].includes(node.kind)));

console.log("work-graph-foundation-ok");
