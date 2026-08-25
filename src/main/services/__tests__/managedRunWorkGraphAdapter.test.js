const { createManagedRunWorkGraphAdapter } = require("../managedRunWorkGraphAdapter");

describe("Managed Run Work Graph migration", () => {
  test("idempotently projects an active run without inventing discovery evidence", () => {
    const initiatives = new Map();
    const adapter = createManagedRunWorkGraphAdapter({ initiatives, now: () => "2026-08-20T00:00:00.000Z" });
    const run = {
      id: "run-1",
      title: "Preserve drafts",
      specification: "Keep active editor values through refresh.",
      phase: "implement",
      status: "running",
      sourceRepoPath: "/repo",
      shapeSessionId: "shape-session",
      specSessionId: "spec-session",
      ticketsSessionId: "tickets-session",
      tasks: [{ id: "ticket-1", title: "Preserve the editor", status: "running", dependencies: [] }],
      events: [],
    };

    const first = adapter.importRun(run);
    const second = adapter.importRun(run);

    expect(second.id).toBe(first.id);
    expect(initiatives.size).toBe(1);
    expect(first).toMatchObject({
      title: "Preserve drafts",
      desiredOutcome: "Outcome not yet stated",
      migration: { legacyManagedRunId: "run-1", adapterKind: "managed-run-v1" },
    });
    expect(first.nodes).toEqual(expect.arrayContaining([
      expect.objectContaining({ id: "legacy:run-1:implement", state: "active" }),
      expect.objectContaining({ id: "legacy:run-1:ticket:ticket-1", parentId: "legacy:run-1:implement" }),
    ]));
    expect(first.nodes.some((node) => ["evidence", "assumption", "decision"].includes(node.kind))).toBe(false);
    expect(first.sessionLinks).toEqual(expect.arrayContaining([
      expect.objectContaining({ sessionId: "shape-session", nodeId: "legacy:run-1:shape" }),
    ]));
  });
});
