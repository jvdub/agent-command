const assert = require("assert");
const { createWorkGraphService } = require("../src/main/services/workGraphService");

let nextId = 0;
const service = createWorkGraphService({
  idFactory: () => String(++nextId),
  now: () => "2026-08-20T00:00:00.000Z",
});
const created = service.dispatch({
  type: "createInitiative",
  input: { title: "Contract probe", desiredOutcome: "The Work Graph is queryable" },
});
const result = service.query({ type: "initiative", initiativeId: created.initiative.id });

assert.equal(result.initiative.revision, 1);
assert.deepEqual(result.projection.regions.map((region) => region.id), ["explore", "deliver"]);
assert.deepEqual(result.initiative.modules.map((module) => module.kind), ["explore", "managed-delivery"]);
console.log("work-graph-contract-ok");
