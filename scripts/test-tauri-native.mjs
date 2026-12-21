import assert from "node:assert/strict";
import test from "node:test";
import { nativeTerminal, nativeWorkspace } from "../src/tauri-renderer/native.ts";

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
