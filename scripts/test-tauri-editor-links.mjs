import assert from "node:assert/strict";
import test from "node:test";
import { editorLinks, parseEditorLink } from "../src/tauri-renderer/editorLink.ts";

test("terminal provider activates relative paths and source locations", () => {
  const opened = [];
  const links = editorLinks("src/main.ts src/main.ts#L10C3 src/main.ts:2:4", 7,
    target => opened.push(parseEditorLink(target)));
  for (const link of links) link.activate();
  assert.deepEqual(opened.map(({ line, column }) => [line, column]), [[1, 1], [10, 3], [2, 4]]);
  assert.equal(links[0].range.start.y, 7);
});

test("parses local file and VS Code line and column locations", () => {
  assert.deepEqual(parseEditorLink("./src/main.ts:16:4"), { path: "src/main.ts", line: 16, column: 4 });
  assert.deepEqual(parseEditorLink("vscode://file/C:/two%20words/a.ts:12:3"),
    { path: "C:/two words/a.ts", line: 12, column: 3 });
  assert.deepEqual(parseEditorLink("file:///home/me/a.ts#L10C8"),
    { path: "/home/me/a.ts", line: 10, column: 8 });
});

test("rejects unrelated schemes, remote hosts, and malformed locations", () => {
  for (const value of ["vscode://command/foo", "file://server/share/a.txt", "file:///a%ZZ",
    "https://example.test/a.ts:10", "file:///a%00", "a.ts:0:1"]) {
    assert.equal(parseEditorLink(value), null, value);
  }
});
