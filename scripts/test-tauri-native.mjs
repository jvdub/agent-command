import assert from "node:assert/strict";
import test from "node:test";
import { nativeExecution, nativeGraph, nativeRuns, nativeTerminal, nativeWorkspace } from "../src/tauri-renderer/native.ts";

function withIpc(invoke) {
  const callbacks = new Map();
  let id = 0;
  globalThis.window = {
    __TAURI_INTERNALS__: {
      invoke,
      transformCallback(callback) {
        callbacks.set(++id, callback);
        return id;
      },
      unregisterCallback(callbackId) { callbacks.delete(callbackId); },
    },
  };
  return callbacks;
}

test("graph and run commands preserve request envelopes and unwrap responses", async () => {
  const calls = [];
  withIpc((command, args) => {
    calls.push([command, args]);
    return command === "graph_query" ? { initiatives: [] } : { id: "run-1" };
  });
  const query = { type: "list", includeArchived: true };
  const command = { type: "create", initiativeId: "initiative-1", nodeId: "delivery", title: "Fixture" };
  assert.deepEqual(await nativeGraph.queryWorkGraph(query), { initiatives: [] });
  assert.deepEqual(await nativeRuns.dispatch(command), { id: "run-1" });
  assert.deepEqual(calls, [["graph_query", { query }], ["run_dispatch", { command }]]);
});

test("execution bridge preserves start, evidence, cancellation and typed rejections", async () => {
  const calls = [];
  const rejection = { code: "conflict", message: "Expected revision changed." };
  withIpc((command, args) => {
    calls.push([command, args]);
    if (command === "run_execution_start") return { runId: "run-1", status: "queued" };
    if (args.attemptId === 1) return "fixture";
    if (args.attemptId === 3) throw rejection;
    return null;
  });
  assert.deepEqual(await nativeExecution.start("run-1", 7, 4, "codex", true), { runId: "run-1", status: "queued" });
  assert.equal(await nativeExecution.evidence("run-1", 1), "fixture");
  assert.equal(await nativeExecution.evidence("run-1", 2), null);
  await assert.rejects(nativeExecution.evidence("run-1", 3), (error) => error === rejection);
  assert.equal(await nativeExecution.cancel("run-1"), null);
  assert.deepEqual(calls, [
    ["run_execution_start", { runId: "run-1", revision: 7, workspaceId: 4, provider: "codex", retry: true }],
    ...[1, 2, 3].map((attemptId) => ["run_execution_evidence", { runId: "run-1", attemptId }]),
    ["run_execution_cancel", { runId: "run-1" }],
  ]);
});

test("editor forwards original bytes and propagates a native save error", async () => {
  const error = { code: "conflict", message: "File changed." };
  withIpc((command, args) => {
    assert.equal(command, "editor_save");
    assert.deepEqual(args, { id: 2, relative: "src/main.ts", expected: "a\r\n", content: "é\n" });
    throw error;
  });
  await assert.rejects(nativeWorkspace.save(2, "src/main.ts", "a\r\n", "é\n"), (value) => value === error);
});

test("terminal read resolves from its channel, not the invoke acknowledgement", async () => {
  const snapshot = { cursor: "2", chunks: [] };
  const callbacks = withIpc((command, { sessionId, cursor, output }) => {
    assert.equal(command, "terminal_read");
    assert.equal(sessionId, 8);
    assert.equal(cursor, "1");
    setImmediate(() => {
      callbacks.get(output.id)({ index: 0, message: snapshot });
      callbacks.get(output.id)({ index: 1, end: true });
    });
    return null;
  });
  assert.equal(await nativeTerminal.read(8, "1"), snapshot);
  assert.equal(callbacks.size, 0);
});
