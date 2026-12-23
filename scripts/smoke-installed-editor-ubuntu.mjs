import { execFile, spawn } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { promisify } from "node:util";

const run = promisify(execFile);
const launchEnv = Object.fromEntries(Object.entries(process.env).filter(([name]) =>
  !/^AGENTIC_COMMAND_.*SMOKE/i.test(name)));
const [, , executable] = process.argv;
if (!executable || process.platform !== "linux" || !process.env.DISPLAY || process.env.AGENTIC_EDITOR_PRIVATE_X11 !== "1") throw new Error("Use smoke-installed-editor-ubuntu.sh in a private X11 session.");
const binary = resolve(executable);
const temp = await mkdtemp(join(tmpdir(), "agentic-editor-"));
const folder = join(temp, "workspace");
const file = join(folder, "verified.txt");
const original = "Original fixture";
const updated = "Saved fixture café";

await mkdir(folder);
await writeFile(file, original);
const port = await new Promise((done, fail) => {
  const server = createServer().listen(0, "127.0.0.1");
  server.once("error", fail);
  server.once("listening", () => {
    const address = server.address();
    server.close(() => done(address.port));
  });
});
const driver = spawn("WebKitWebDriver", [`--port=${port}`], {
  cwd: temp,
  env: { ...launchEnv, AGENTIC_COMMAND_SMOKE_PROFILE: join(temp, "profile"), TAURI_WEBVIEW_AUTOMATION: "true" },
  stdio: ["ignore", "ignore", "inherit"],
});
const exited = new Promise((done, fail) => {
  driver.once("error", fail);
  driver.once("exit", done);
});
exited.catch(() => {});

async function poll(label, action, timeout = 15000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const result = await action();
    if (result) return result;
    await wait(100);
  }
  throw new Error(`Timed out waiting for ${label}`);
}

async function request(path, method = "GET", body) {
  const response = await fetch(`http://127.0.0.1:${port}${path}`, {
    method, body: JSON.stringify(body),
    headers: { "Content-Type": "application/json" },
    signal: AbortSignal.timeout(10000),
  });
  const { value } = await response.json();
  if (!response.ok) throw new Error(`WebDriver ${method} ${path}: ${value?.message}`);
  return value;
}
let session;
const evaluate = (fn, arg = null) => request(`/session/${session}/execute/sync`, "POST", {
  script: `return (${fn})(arguments[0]);`, args: [arg],
});
async function open() {
  ({ sessionId: session } = await request("/session", "POST", {
    capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary, args: [] } } },
  }));
  await poll("app", () => evaluate(() => document.querySelector("#terminal-start")?.disabled === false));
  // The native chooser can block WebKit's JavaScript request until it closes.
  await evaluate(() => document.querySelector("#files-tab").click());
  const click = evaluate(() => document.querySelector("#workspace-pick").click());
  click.catch(() => {});
  const win = await poll("native folder chooser", async () => {
    const ids = await run("xdotool", ["search", "--onlyvisible", "--name", "^Open workspace$"]).catch(() => null);
    const matches = ids?.stdout.trim().split(/\s+/).filter(Boolean) ?? [];
    if (matches.length > 1) throw new Error("More than one workspace chooser in the private display");
    return matches[0];
  });
  const pid = (await run("xdotool", ["getwindowpid", win])).stdout.trim();
  if (!/^\d+$/.test(pid)) throw new Error("Workspace chooser did not report an owning PID");
  async function selectNamed(name, role) {
    const p = await poll(name, async () => (await run("/usr/bin/python3", ["scripts/select-installed-workspace-ubuntu.py", pid, name, role], { timeout: 2000 }).catch(() => null))?.stdout.trim());
    const coordinates = p.split(/\s+/);
    if (coordinates.length !== 2 || !coordinates.every((value) => /^\d+$/.test(value))) throw new Error("Invalid chooser control location");
    await run("xdotool", ["mousemove", ...coordinates, "click", "1"]);
  }
  await selectNamed(basename(temp), "label");
  await selectNamed("workspace", "table cell");
  await selectNamed("Open", "push button");
  await click;

  try { await poll("file in chosen workspace", () => evaluate(() => {
    if (document.querySelector("#workspace-name")?.textContent !== "workspace") return false;
    const file = [...document.querySelectorAll("#workspace-tree button")].find((button) => button.textContent.trim() === "verified.txt");
    file?.click();
    return !!file;
  })); } catch (error) {
    console.error(await evaluate(() => ({
      folder: document.querySelector("#workspace-name")?.textContent,
      picking: document.querySelector("#workspace-pick")?.disabled,
      error: document.querySelector("#workspace-error:not([hidden])")?.textContent,
      tree: document.querySelector("#workspace-tree")?.textContent?.slice(0, 120),
    })));
    throw error;
  }
  await poll("Monaco file", () => evaluate(() => document.querySelector("[data-editor-path]")?.textContent.includes("verified.txt")
    && !!document.querySelector(".monaco-editor .view-lines")));
}

try {
  await poll("WebKit driver", () => request("/status").catch(() => null));
  await open();
  await poll("original editor text", () => evaluate((text) => document.querySelector(".monaco-editor .view-lines").textContent.replaceAll("\u00a0", " ").includes(text), original));
  await evaluate(() => document.querySelector(".monaco-editor textarea").focus());
  const actions = [
    { type: "keyDown", value: "\uE009" }, { type: "keyDown", value: "a" },
    { type: "keyUp", value: "a" }, { type: "keyUp", value: "\uE009" },
    ...Array.from(updated).flatMap((value) => [{ type: "keyDown", value }, { type: "keyUp", value }]),
  ];
  await request(`/session/${session}/actions`, "POST", { actions: [{ type: "key", id: "editor-keyboard", actions }] });
  await poll("save button", () => evaluate(() => document.querySelector("[data-editor-save]").disabled === false));
  await evaluate(() => document.querySelector("[data-editor-save]").click());
  await poll("updated file on disk", async () => (await readFile(file, "utf8")) === updated);
  await request(`/session/${session}`, "DELETE");
  session = null;
  await open();
  await poll("saved editor text after relaunch", () => evaluate((text) => document.querySelector(".monaco-editor .view-lines").textContent.replaceAll("\u00a0", " ").includes(text), updated));
  console.log("Installed editor opened an OS-selected workspace, saved a file, and reopened it after relaunch.");
} finally {
  if (session) await request(`/session/${session}`, "DELETE").catch(() => {});
  if (driver.exitCode === null) driver.kill();
  await exited.catch(() => {});
  await rm(temp, { recursive: true, force: true, maxRetries: 12, retryDelay: 200 });
}
