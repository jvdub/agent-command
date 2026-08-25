const { createWorkGraphService } = require("../workGraphService");

describe("Work Graph interface", () => {
  test("creates an outcome-focused initiative with Explore and Deliver regions", () => {
    const initiatives = new Map();
    const service = createWorkGraphService({ initiatives });

    const result = service.dispatch({
      type: "createInitiative",
      input: {
        title: "Reduce failed session restarts",
        desiredOutcome: "Users can resume interrupted work reliably",
      },
    });

    expect(result.initiative).toMatchObject({
      title: "Reduce failed session restarts",
      desiredOutcome: "Users can resume interrupted work reliably",
      status: "active",
      revision: 1,
    });
    expect(service.query({ type: "initiative", initiativeId: result.initiative.id })).toMatchObject({
      initiative: {
        modules: [
          { kind: "explore", region: "explore" },
          { kind: "managed-delivery", region: "deliver" },
        ],
      },
      projection: {
        regions: [
          { id: "explore", title: "Explore" },
          { id: "deliver", title: "Deliver" },
        ],
      },
    });
  });
});
