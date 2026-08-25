const { createWorkGraphService } = require("../workGraphService");

describe("Work Graph actions", () => {
  function setup() {
    let nextId = 0;
    const service = createWorkGraphService({
      idFactory: () => String(++nextId),
      now: () => "2026-08-20T00:00:00.000Z",
    });
    const created = service.dispatch({
      type: "createInitiative",
      input: { title: "Improve authoring", desiredOutcome: "Drafts survive refreshes" },
    });
    return { service, created };
  }

  test("adds learning only through guided actions and rejects stale revisions", () => {
    const { service, created } = setup();
    const outcome = created.initiative.nodes.find((node) => node.kind === "outcome");
    const updated = service.dispatch({
      type: "applyAction",
      initiativeId: created.initiative.id,
      nodeId: outcome.id,
      actionId: "explore.add-evidence",
      expectedRevision: 1,
      input: { title: "Editor refresh reproduction", summary: "Typing disappears during an asynchronous refresh." },
    });

    expect(updated.initiative.nodes).toEqual(expect.arrayContaining([
      expect.objectContaining({ kind: "evidence", title: "Editor refresh reproduction" }),
    ]));
    expect(() => service.dispatch({
      type: "applyAction",
      initiativeId: created.initiative.id,
      nodeId: outcome.id,
      actionId: "explore.add-assumption",
      expectedRevision: 1,
      input: { title: "Stale proposal" },
    })).toThrow(/changed from revision/i);
  });

  test("permits proportionate delivery paths but retains implement and verify", () => {
    const { service, created } = setup();
    const delivery = created.initiative.nodes.find((node) => node.kind === "delivery");
    const configured = service.dispatch({
      type: "applyAction",
      initiativeId: created.initiative.id,
      nodeId: delivery.id,
      actionId: "delivery.configure",
      expectedRevision: 1,
      input: { capabilities: ["shape", "implement", "verify"] },
    });
    expect(configured.initiative.nodes.find((node) => node.id === delivery.id).data.capabilities)
      .toEqual(["shape", "implement", "verify"]);
    expect(() => service.dispatch({
      type: "applyAction",
      initiativeId: created.initiative.id,
      nodeId: delivery.id,
      actionId: "delivery.configure",
      expectedRevision: 2,
      input: { capabilities: ["implement"] },
    })).toThrow(/verify is required/i);
  });
});
