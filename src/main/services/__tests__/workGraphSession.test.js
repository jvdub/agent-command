const { createWorkGraphService } = require("../workGraphService");

describe("Work Graph node sessions", () => {
  test("creates, links, and prompts a node session in that order", () => {
    const calls = [];
    const sessionService = {
      startSession: (options, cwd) => {
        calls.push(["create", options, cwd]);
        return { id: "session-1", ...options, cwd };
      },
      writeToSession: (sessionId, prompt) => calls.push(["prompt", sessionId, prompt]),
      stopSessionById: (sessionId) => calls.push(["stop", sessionId]),
    };
    const workerProviderRegistry = {
      buildInteractiveLaunch: () => ({ command: "codex", args: [], provider: "codex", model: "" }),
    };
    const service = createWorkGraphService({ sessionService, workerProviderRegistry });
    const created = service.dispatch({
      type: "createInitiative",
      input: { title: "Explore reliability", desiredOutcome: "Restarts succeed", repositories: [{ path: "/repo" }] },
    });
    const outcome = created.initiative.nodes.find((node) => node.kind === "outcome");

    const result = service.dispatch({
      type: "applyAction",
      actionId: "session.start",
      initiativeId: created.initiative.id,
      nodeId: outcome.id,
      expectedRevision: 1,
      input: { purpose: "Challenge the current assumptions" },
    });

    expect(result.session).toMatchObject({ id: "session-1" });
    expect(calls.map(([name]) => name)).toEqual(["create", "prompt"]);
    expect(result.initiative.sessionLinks).toEqual([
      expect.objectContaining({ nodeId: outcome.id, sessionId: "session-1", contributionState: "active" }),
    ]);
    expect(calls[1][2]).toContain("Desired outcome: Restarts succeed");
    expect(calls[1][2]).toContain("Challenge the current assumptions");
  });
});
