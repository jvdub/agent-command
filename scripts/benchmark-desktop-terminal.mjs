import { chromium } from "@playwright/test";
import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { arch, cpus, platform, release, tmpdir, version } from "node:os";
import { basename, join, resolve } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { promisify } from "node:util";

const run = promisify(execFile);
const windows = process.platform === "win32";
const arguments_ = process.argv.slice(2);
const modes = arguments_.filter((argument) => argument.startsWith("--"));
const [binaryArg, trialsArg = "3", extra] = arguments_.filter((argument) => !argument.startsWith("--"));
const workloads = modes.includes("--workloads");
const validMode = modes.length === 0 || (modes.length === 1 && ["--tauri-only", "--workloads"].includes(modes[0]));
const trials = Number(trialsArg);
if (!binaryArg || extra || !validMode || !Number.isInteger(trials) || trials < 1 || trials > 20 ||
    !["win32", "linux"].includes(process.platform)) {
  throw new Error("Usage: node scripts/benchmark-desktop-terminal.mjs <tauri-binary> [1-20 trials] [--workloads]");
}
const binary = resolve(binaryArg);
const root = process.cwd();
const fixture = "scripts/fixtures/terminal-benchmark.cjs";

async function poll(label, check, timeout = 15_000) {
  const deadline = performance.now() + timeout;
  while (performance.now() < deadline) {
    const result = await check();
    if (result) return result;
    await wait(25);
  }
  throw new Error(`Timed out waiting for ${label}`);
}

async function getPort() {
  const server = createServer().listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address();
  await new Promise((done) => server.close(done));
  return port;
}

function launch(binary, args, env) {
  const child = spawn(binary, args, { cwd: root, env, stdio: ["ignore", "ignore", "inherit"], windowsHide: true });
  const exited = new Promise((done, fail) => {
    child.once("error", fail);
    child.once("exit", done);
  });
  // Surface a failed launch during polling without an unhandled rejection.
  exited.catch(() => {});
  return { child, exited };
}

async function terminate({ child, exited }) {
  if (child.exitCode === null && child.signalCode === null) child.kill();
  await exited;
}

function playwrightView(page, pid, close) {
  const textarea = page.locator("#terminal .xterm-helper-textarea");
  const errors = [];
  page.on("pageerror", (error) => {
    if (errors.length < 10) errors.push(error.message);
  });
  return {
    pid, close, errors,
    evaluate: (script, args) => page.evaluate(script, args),
    type: async (text) => {
      await textarea.focus({ timeout: 5_000 });
      await page.keyboard.insertText(text);
    },
    enter: () => page.keyboard.press("Enter"),
  };
}

class DebuggerUnavailable extends Error {}

async function openWebView2(profile) {
  const port = await getPort();
  const endpoint = `http://127.0.0.1:${port}`;
  const app = launch(binary, [], {
    ...process.env,
    AGENTIC_COMMAND_SMOKE_PROFILE: profile,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
  });
  let browser;
  const close = async () => {
    try { await browser?.close(); } finally { await terminate(app); }
  };
  try {
    try {
      await poll("WebView2 debugger", async () => {
        if (app.child.exitCode !== null || app.child.signalCode !== null) {
          throw new Error("App exited before the WebView2 debugger became available");
        }
        return (await fetch(`${endpoint}/json/version`).catch(() => null))?.ok;
      }, 45_000);
    } catch (error) {
      const ready = await readFile(join(profile, "webview-ready"), "utf8").catch(() => "");
      if (error.message === "Timed out waiting for WebView2 debugger" && ready === "ready\n") {
        throw new DebuggerUnavailable("WebView2 rendered the app but did not expose its debugging endpoint.");
      }
      throw error;
    }
    browser = await chromium.connectOverCDP(endpoint, { timeout: 10_000 });
    const context = browser.contexts()[0];
    const page = context.pages()[0] ?? await context.waitForEvent("page", { timeout: 10_000 });
    await page.waitForURL("http://tauri.localhost/**", { waitUntil: "domcontentloaded" });
    return playwrightView(page, app.child.pid, close);
  } catch (error) {
    await close();
    throw error;
  }
}

async function openWebKit(profile) {
  const port = await getPort();
  const endpoint = `http://127.0.0.1:${port}`;
  const driver = launch("WebKitWebDriver", [`--port=${port}`], {
    ...process.env,
    AGENTIC_COMMAND_SMOKE_PROFILE: profile,
    TAURI_WEBVIEW_AUTOMATION: "true",
  });
  let session;
  async function request(path, method = "GET", body) {
    const response = await fetch(endpoint + path, {
      method, body: JSON.stringify(body),
      headers: { "Content-Type": "application/json" },
      signal: AbortSignal.timeout(20_000),
    });
    const { value } = await response.json();
    if (!response.ok) throw new Error(`WebKitWebDriver ${method} ${path}: ${value?.message}`);
    return value;
  }
  const close = async () => {
    try {
      if (session) await request(`/session/${session}`, "DELETE");
    } finally {
      await terminate(driver);
    }
  };
  try {
    await poll("WebKitWebDriver", () => request("/status").catch(() => null));
    ({ sessionId: session } = await request("/session", "POST", {
      capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary, args: [] } } },
    }));
    const children = descendants(await processTable(), driver.child.pid);
    const app = children.find(({ name }) => name === basename(binary));
    if (!app) throw new Error("Unable to find the Tauri process launched by WebKitWebDriver");
    const evaluate = (script, args) => request(`/session/${session}/execute/sync`, "POST", {
      script: `return (${script})(arguments[0]);`, args: [args ?? null],
    });
    const send = async (text) => {
      await evaluate(() => document.querySelector("#terminal .xterm-helper-textarea").focus());
      const actions = Array.from(text).flatMap((value) => [
        { type: "keyDown", value }, { type: "keyUp", value },
      ]);
      await request(`/session/${session}/actions`, "POST", {
        actions: [{ type: "key", id: "terminal-keyboard", actions }],
      });
    };
    return {
      pid: app.pid, close, evaluate, type: send,
      // WebKit maps WebDriver Return to the primary Enter key used by xterm.
      enter: () => send("\uE006"),
    };
  } catch (error) {
    await close();
    throw error;
  }
}

async function processTable() {
  const { stdout } = windows
    ? await run("pwsh", ["-NoProfile", "-NonInteractive", "-Command",
      "Get-CimInstance Win32_Process | ForEach-Object { '{0} {1} {2} {3}' -f $_.ProcessId,$_.ParentProcessId,([double]$_.WorkingSetSize / 1024),$_.Name }"],
    { timeout: 10_000, windowsHide: true })
    : await run("ps", ["-eo", "pid=,ppid=,rss=,comm="], { timeout: 10_000 });
  return stdout.trim().split(/\r?\n/).map((line) => {
    const [pid, ppid, kib, name] = line.trim().split(/\s+/);
    return { pid: Number(pid), ppid: Number(ppid), kib: Number(kib), name };
  });
}

function descendants(table, pid) {
  const seen = new Set([pid]);
  const queue = [pid];
  const children = [];
  for (const parent of queue) {
    for (const entry of table) {
      if (entry.ppid === parent && !seen.has(entry.pid)) {
        seen.add(entry.pid);
        queue.push(entry.pid);
        children.push(entry);
      }
    }
  }
  return children;
}

async function memory(pid) {
  const table = await processTable();
  const app = table.find((entry) => entry.pid === pid);
  if (!app) throw new Error(`App process ${pid} exited during memory sampling`);
  return [app, ...descendants(table, pid)].reduce((total, entry) => total + entry.kib, 0) / 1024;
}

async function startTerminal(view, directory = root, label = "Benchmark") {
  await poll("Tauri start control", () => view.evaluate(
    () => document.readyState === "complete" && document.querySelector("#terminal-start")?.disabled === false,
  ));
  await view.evaluate(({ executable, directory, label, fixture }) => {
    if (document.querySelector("#terminal-launch").hidden) document.querySelector("#terminal-launcher").click();
    const values = { "#terminal-program": executable, "#terminal-args": JSON.stringify([fixture]), "#terminal-directory": directory, "#terminal-label": label };
    for (const [selector, value] of Object.entries(values)) {
      const field = document.querySelector(selector);
      field.value = value;
      field.dispatchEvent(new Event("input", { bubbles: true }));
    }
    document.querySelector("#terminal-start").click();
  }, { executable: process.execPath, directory, label, fixture: resolve(root, fixture) });
}

function screenHas(view, text) {
  return view.evaluate(
    (marker) => document.querySelector("#terminal .xterm-rows")?.textContent?.includes(marker) ?? false,
    text,
  );
}

async function reportFailure(engine, view, profile) {
  const state = await view?.evaluate(() => ({
    nativeStatus: document.querySelector("#native-status")?.textContent?.trim(),
    terminalRows: document.querySelector("#terminal .xterm-rows")?.textContent?.slice(-1000),
  })).catch(() => null);
  console.error(`${engine} benchmark state: ${JSON.stringify({ ...state, rendererErrors: view?.errors })}`);
  const diagnostics = await readFile(join(profile, "agentic-command.log"), "utf8").catch(() => "");
  if (diagnostics) console.error(diagnostics.trimEnd().split("\n").slice(-12).join("\n"));
}

const sessionCount = 4;
const trackedFiles = 10_000;
const changedFiles = 1_000;
const untrackedFiles = 1_000;
const editorFile = "benchmark.txt";
const editorMarker = "BENCH-EDITOR-READY";

async function makeRepository(directory) {
  await mkdir(directory);
  const git = (...args) => run("git", ["-C", directory, ...args], { timeout: 60_000, windowsHide: true });
  await git("init", "--quiet");
  await git("config", "core.autocrlf", "false");
  await writeFile(join(directory, editorFile), `${editorMarker}\n${"benchmark line\n".repeat(1000)}`);
  const file = (group, index) => join(directory, group, `${index}.txt`);
  for (let group = 0; group < 100; group++) {
    const name = `tracked-${group}`;
    await mkdir(join(directory, name));
    await Promise.all(Array.from({ length: trackedFiles / 100 }, (_, index) => writeFile(file(name, index), "tracked fixture\n")));
  }
  await git("add", ".");
  await git("-c", "user.name=Benchmark", "-c", "user.email=benchmark@example.invalid",
    "-c", "core.hooksPath=.git/no-hooks", "-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "Benchmark fixture");
  await mkdir(join(directory, "untracked"));
  for (let index = 0; index < changedFiles; index += 100) {
    await Promise.all(Array.from({ length: 100 }, (_, offset) => writeFile(file(`tracked-${index / 100}`, offset), "modified fixture\n")));
  }
  for (let index = 0; index < untrackedFiles; index += 100) {
    await Promise.all(Array.from({ length: 100 }, (_, offset) => writeFile(file("untracked", index + offset), "untracked fixture\n")));
  }
}

async function measureWorkloads(view, directory) {
  const start = performance.now();
  for (let index = 1; index <= sessionCount; index++) {
    await startTerminal(view, directory, `Benchmark ${index}`);
    await poll(`session ${index} prompt`, () => view.evaluate(({ label, count }) => {
      const rows = document.querySelectorAll(".session-row");
      return rows.length === count && [...rows].some((row) => row.title === label) &&
        document.querySelector("#terminal .xterm-rows")?.textContent.includes("BENCH-PROMPT>");
    }, { label: `Benchmark ${index}`, count: index }));
  }
  const concurrentReadyMs = performance.now() - start;
  const idleMiB = await memory(view.pid);
  await view.evaluate(async (count) => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const running = (await invoke("terminal_list")).filter(({ isRunning }) => isRunning);
    if (running.length !== count) throw new Error(`Expected ${count} running sessions`);
    await Promise.all(running.map(({ processId }) => invoke("terminal_input", { sessionId: processId, input: "burst\r" })));
  }, sessionCount);
  await poll("foreground burst", () => screenHas(view, "BENCH-BURST>"));
  await view.type("probe");
  const sent = performance.now();
  await view.enter();
  await poll("foreground echo during concurrent bursts", async () => {
    if (await screenHas(view, "BENCH-ECHO-IDLE>")) throw new Error("Foreground burst ended before the probe");
    return screenHas(view, "BENCH-ECHO-LOADED>");
  });
  const concurrentEchoMs = performance.now() - sent;
  const sustainedMiB = await memory(view.pid);
  await poll("foreground burst complete", () => screenHas(view, "BENCH-DONE>"));

  const expected = changedFiles + untrackedFiles;
  await view.evaluate(() => document.querySelector("#files-tab").click());
  await poll("initial Git results and editor fixture", () => view.evaluate(({ expected, editorFile }) =>
    document.querySelectorAll("#modified-files-list .modified-file").length === expected &&
    [...document.querySelectorAll(".tree-file")].some((element) => element.title === editorFile), { expected, editorFile }));
  // Measure inside the WebView so driver polling cadence does not affect these timings.
  await view.evaluate(({ editorFile, marker }) => {
    const started = performance.now();
    const host = document.querySelector("#workspace-editor");
    const observer = new MutationObserver(() => {
      if (!host.querySelector(".view-lines")?.textContent.includes(marker)) return;
      observer.disconnect();
      window.benchmarkEditorMs = performance.now() - started;
    });
    observer.observe(host, { childList: true, subtree: true, characterData: true });
    [...document.querySelectorAll(".tree-file")].find((element) => element.title === editorFile).click();
  }, { editorFile, marker: editorMarker });
  const firstEditorMs = await poll("first editor text", () => view.evaluate(() => window.benchmarkEditorMs ?? null));
  await view.evaluate(() => {
    const list = document.querySelector("#modified-files-list");
    window.benchmarkStarted = performance.now();
    window.benchmarkPaintMs = undefined;
    const observer = new MutationObserver(() => {
      if (!list.childElementCount) return;
      observer.disconnect();
      window.benchmarkPaintMs = performance.now() - window.benchmarkStarted;
    });
    observer.observe(list, { childList: true });
    document.querySelector("#workspace-refresh").click();
  });
  const gitScanMs = await poll("Git scan and changed rows", () => view.evaluate((expected) => {
    if (document.querySelectorAll("#modified-files-list .modified-file").length !== expected) return null;
    return window.benchmarkPaintMs;
  }, expected));
  await view.evaluate(async () => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const sessions = await invoke("terminal_list");
    await Promise.all(sessions.filter(({ isRunning }) => isRunning)
      .map(({ processId }) => invoke("terminal_stop", { sessionId: processId })));
  });
  return { concurrentReadyMs, idleMiB, sustainedMiB, concurrentEchoMs, firstEditorMs, gitScanMs };
}

async function measure(engine, directory) {
  const profile = await mkdtemp(join(tmpdir(), "agentic benchmark "));
  let view;
  try {
    const started = performance.now();
    view = await (windows ? openWebView2 : openWebKit)(profile);
    if (workloads) return await measureWorkloads(view, directory);
    await startTerminal(view);
    await poll("terminal prompt", () => screenHas(view, "BENCH-PROMPT>"));
    const coldPromptMs = performance.now() - started;
    await wait(750);
    const idleMiB = await memory(view.pid);
    await view.type("burst");
    await view.enter();
    await poll("start of continuous output", () => screenHas(view, "BENCH-BURST>"));
    await wait(1_000);
    const sustainedMiB = await memory(view.pid);
    await view.type("probe");
    const sent = performance.now();
    await view.enter();
    await poll("PTY echo during continuous output", async () => {
      if (await screenHas(view, "BENCH-ECHO-LOADED>")) return true;
      if (await screenHas(view, "BENCH-ECHO-IDLE>")) throw new Error("Fixture finished output before handling the probe");
      return false;
    });
    const loadedEchoMs = performance.now() - sent;
    await poll("end of continuous output", () => screenHas(view, "BENCH-DONE>"));
    await view.type("quit");
    await view.enter();
    await poll("fixture shutdown", () => screenHas(view, "BENCH-QUIT>"));
    return { coldPromptMs, idleMiB, sustainedMiB, loadedEchoMs };
  } catch (error) {
    await reportFailure(engine, view, profile);
    throw error;
  } finally {
    try { await view?.close(); } finally {
      await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    }
  }
}

const results = { Tauri: [] };
const repository = workloads ? await mkdtemp(join(tmpdir(), "agentic benchmark repo ")) : undefined;
const directory = repository && join(repository, "workspace");
try {
  if (directory) await makeRepository(directory);
  for (let trial = 0; trial < trials; trial++) {
    let sample;
    try {
      sample = await measure("Tauri", directory);
    } catch (error) {
      if (error instanceof DebuggerUnavailable && process.env.GITHUB_ACTIONS === "true") {
        console.error(error.message);
        process.exitCode = 77;
        break;
      }
      throw error;
    }
    results.Tauri.push(sample);
    console.error(`Tauri trial ${trial + 1}: ${JSON.stringify(sample)}`);
  }
} finally {
  if (repository) await rm(repository, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
if (process.exitCode === 77) process.exit(77);
function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}
const medians = Object.fromEntries(Object.entries(results).map(([engine, samples]) => [
  engine,
  Object.fromEntries(Object.keys(samples[0]).map((key) => [
    key, Number(median(samples.map((sample) => sample[key])).toFixed(1)),
  ])),
]));
const report = JSON.stringify({
  host: { os: platform(), version: version(), kernel: release(), arch: arch(), cpu: cpus()[0]?.model },
  node: process.version,
  appBuild: { Tauri: basename(binary) },
  ...(workloads ? { workload: { sessions: sessionCount, tracked: trackedFiles + 1, modified: changedFiles, untracked: untrackedFiles } } : {}),
  trials, medians, results,
}, null, 2);
if (process.env.AGENTIC_BENCHMARK_OUTPUT) {
  await writeFile(process.env.AGENTIC_BENCHMARK_OUTPUT, report + "\n");
}
console.log(report);
