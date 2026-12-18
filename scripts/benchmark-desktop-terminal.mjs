import { _electron as electron, chromium } from "@playwright/test";
import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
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
const tauriOnly = modes[0] === "--tauri-only";
const trials = Number(trialsArg);
if (!binaryArg || extra || modes.length !== Number(tauriOnly) || !Number.isInteger(trials) || trials < 1 || trials > 20 ||
    !["win32", "linux"].includes(process.platform)) {
  throw new Error("Usage: node scripts/benchmark-desktop-terminal.mjs <tauri-binary> [1-20 trials] [--tauri-only]");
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

async function openElectron(profile) {
  const env = { ...process.env, APPDATA: profile, LOCALAPPDATA: profile };
  delete env.ELECTRON_RUN_AS_NODE;
  const args = [`--user-data-dir=${profile}`, root];
  if (process.env.CI) args.unshift("--disable-gpu", "--no-sandbox");
  const app = await electron.launch({ args, cwd: root, env });
  try {
    const page = await app.firstWindow();
    await page.waitForLoadState("domcontentloaded");
    return playwrightView(page, app.process().pid, () => app.close());
  } catch (error) {
    await app.close();
    throw error;
  }
}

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
    await poll("WebView2 debugger", async () => (await fetch(`${endpoint}/json/version`).catch(() => null))?.ok);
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

async function startTerminal(view, engine) {
  const button = engine === "Electron" ? "#new-session-button" : "#terminal-start";
  await poll(`${engine} start control`, () => view.evaluate(
    (selector) => document.readyState === "complete" && document.querySelector(selector)?.disabled === false,
    button,
  ));
  if (engine === "Electron") {
    await view.evaluate(() => {
      const region = document.querySelector("#toast-region");
      window.benchmarkNotices = [];
      if (region) {
        new MutationObserver(() => {
          for (const toast of region.querySelectorAll(".toast")) {
            const notice = toast.textContent.trim();
            if (notice && !window.benchmarkNotices.includes(notice)) window.benchmarkNotices.push(notice);
          }
        }).observe(region, { childList: true, subtree: true });
      }
      document.querySelector("#new-session-button").click();
    });
  }
  await view.evaluate(({ engine, executable, root, fixture }) => {
    const values = engine === "Electron"
      ? { "#label": "Benchmark", "#command": executable, "#args": fixture, "#cwd": root }
      : { "#terminal-program": executable, "#terminal-args": JSON.stringify([fixture]), "#terminal-directory": root };
    for (const [selector, value] of Object.entries(values)) {
      const field = document.querySelector(selector);
      field.value = value;
      field.dispatchEvent(new Event("input", { bubbles: true }));
    }
    document.querySelector(engine === "Electron" ? "#start-session" : "#terminal-start").click();
  }, { engine, executable: process.execPath, root, fixture });
}

function screenHas(view, text) {
  return view.evaluate(
    (marker) => document.querySelector("#terminal .xterm-rows")?.textContent?.includes(marker) ?? false,
    text,
  );
}

async function reportFailure(engine, view, profile) {
  const state = await view?.evaluate(() => ({
    notices: window.benchmarkNotices?.slice(-8),
    commandReadiness: document.querySelector("#command-readiness")?.textContent?.trim(),
    nativeStatus: document.querySelector("#native-status")?.textContent?.trim(),
    terminalRows: document.querySelector("#terminal .xterm-rows")?.textContent?.slice(-1000),
  })).catch(() => null);
  console.error(`${engine} benchmark state: ${JSON.stringify({ ...state, rendererErrors: view?.errors })}`);
  if (engine === "Electron") {
    const diagnostics = await readFile(join(profile, "agentic-command.log"), "utf8").catch(() => "");
    if (diagnostics) console.error(diagnostics.trimEnd().split("\n").slice(-12).join("\n"));
  }
}

async function measure(engine) {
  const profile = await mkdtemp(join(tmpdir(), "agentic benchmark "));
  let view;
  try {
    const started = performance.now();
    view = await (engine === "Electron" ? openElectron : windows ? openWebView2 : openWebKit)(profile);
    await startTerminal(view, engine);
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

const results = tauriOnly ? { Tauri: [] } : { Electron: [], Tauri: [] };
for (let trial = 0; trial < trials; trial++) {
  const order = tauriOnly ? ["Tauri"] : trial % 2 === 0 ? ["Electron", "Tauri"] : ["Tauri", "Electron"];
  for (const engine of order) {
    const sample = await measure(engine);
    results[engine].push(sample);
    console.error(`${engine} trial ${trial + 1}: ${JSON.stringify(sample)}`);
  }
}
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
  appBuild: { ...(!tauriOnly && { Electron: "repository source" }), Tauri: basename(binary) },
  trials, medians, results,
}, null, 2);
if (process.env.AGENTIC_BENCHMARK_OUTPUT) {
  await writeFile(process.env.AGENTIC_BENCHMARK_OUTPUT, report + "\n");
}
console.log(report);
