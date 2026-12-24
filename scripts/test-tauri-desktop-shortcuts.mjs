import { deepStrictEqual, match, strictEqual } from "node:assert";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { desktopShortcut } from "../src/tauri-renderer/desktopShortcuts.ts";
import { pasteCurrentTerminal } from "../src/tauri-renderer/desktopClipboard.ts";

const terminal = { focus: "terminal", launcherOpen: false, findOpen: false };
const editable = { ...terminal, focus: "editable" };

test("appearance lives in a dedicated preferences dialog", () => {
  const html = readFileSync(new URL("../src/tauri-renderer/index.html", import.meta.url), "utf8");
  match(html, /<dialog\b[^>]*id="app-preferences"[^>]*>(?:(?!<\/dialog>)[\s\S])*id="desktop-theme"/);
});

function key(value, overrides = {}) {
  return {
    key: value,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    repeat: false,
    isComposing: false,
    defaultPrevented: false,
    ...overrides,
  };
}

test("launcher opens from a focused terminal and handles Escape while its form has focus", () => {
  const open = key("N", { ctrlKey: true, shiftKey: true });
  strictEqual(desktopShortcut(open, terminal), "openLauncher");
  strictEqual(desktopShortcut(open, { ...editable, launcherOpen: true }), null);
  strictEqual(desktopShortcut(key("Escape"), { ...editable, launcherOpen: true }), "dismissLauncher");
  strictEqual(desktopShortcut(key("Escape"), terminal), null);
});

test("terminal key actions leave native editing shortcuts available in launcher and find fields", () => {
  const copy = key("c", { ctrlKey: true });
  const paste = key("V", { ctrlKey: true, shiftKey: true });
  const find = key("f", { ctrlKey: true });
  for (const event of [copy, paste, find]) {
    strictEqual(desktopShortcut(event, editable), null);
    strictEqual(desktopShortcut(event, { ...terminal, launcherOpen: true }), null);
  }
  strictEqual(desktopShortcut(copy, terminal), "copyOrInterrupt");
  strictEqual(desktopShortcut(key("C", { ctrlKey: true, shiftKey: true }), terminal), "copyTerminal");
  strictEqual(desktopShortcut(paste, terminal), "pasteTerminal");
  strictEqual(desktopShortcut(find, terminal), "findTerminal");
  strictEqual(desktopShortcut(key("Escape"), { ...editable, findOpen: true }), "dismissFind");
});

test("modifier and event state leave normal shell and editor input available", () => {
  for (const overrides of [
    { altKey: true },
    { repeat: true },
    { isComposing: true },
    { defaultPrevented: true },
  ]) {
    strictEqual(desktopShortcut(key("c", { ctrlKey: true, ...overrides }), terminal), null);
  }
  for (const value of ["s", "p", "x"]) {
    strictEqual(desktopShortcut(key(value, { ctrlKey: true }), terminal), null);
  }
});

test("clipboard paste preserves multiline Unicode and ignores a remounted terminal", async () => {
  const received = [];
  const first = { paste: (text) => received.push(["first", text]) };
  const second = { paste: (text) => received.push(["second", text]) };
  const text = "café 😀\n雪 second line\n";
  let selected = first;
  await pasteCurrentTerminal(() => selected, () => true, async () => text);
  let supplyText;
  const pending = pasteCurrentTerminal(() => selected, () => true, () =>
    new Promise((resolve) => { supplyText = resolve; }));
  selected = second;
  supplyText(text);
  await pending;
  await pasteCurrentTerminal(() => selected, () => false, async () => text);
  deepStrictEqual(received, [["first", text]]);
});
