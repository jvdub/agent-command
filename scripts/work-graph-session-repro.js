const assert = require("assert");
const { createWorkGraphService } = require("../src/main/services/workGraphService");

const calls = [];
const graph = createWorkGraphService({
  sessionService: {
    startSession: (options, cwd) => {
      calls.push(["create", cwd]);
      return { id: "session-1", ...options, cwd };
    },
    writeToSession: (sessionId, prompt) => calls.push(["prompt", sessionId, prompt]),
    stopSessionById: (sessionId) => calls.push(["stop", sessionId]),
  },
  workerProviderRegistry: {
    buildInteractiveLaunch: () => ({ command: "codex", args: [] }),
  },
});
const created = graph.dispatch({
  type: "createInitiative",
  input: { title: "Session probe", desiredOutcome: "Node sessions start", repositories: [{ path: "/repo" }] },
});
const outcome = created.initiative.nodes.find((node) => node.kind === "outcome");
const result = graph.dispatch({
  type: "applyAction",
  actionId: "session.start",
  initiativeId: created.initiative.id,
  nodeId: outcome.id,
  expectedRevision: 1,
  input: { purpose: "Challenge assumptions" },
});

assert.deepEqual(calls.map(([name]) => name), ["create", "prompt"]);
assert.equal(result.initiative.sessionLinks[0].sessionId, "session-1");
assert.match(calls[1][2], /Desired outcome: Node sessions start/u);
assert.match(calls[1][2], /Challenge assumptions/u);
console.log("work-graph-session-ok");
