import { chromium } from "@playwright/test";
import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { promisify } from "node:util";

const [, , executable] = process.argv;
if (!executable || process.platform !== "win32") {
  throw new Error("Usage on Windows: node scripts/smoke-installed-editor.mjs INSTALLED_EXECUTABLE");
}
const run = promisify(execFile);
const launchEnv = Object.fromEntries(Object.entries(process.env).filter(([name]) =>
  !/^AGENTIC_COMMAND_.*SMOKE/i.test(name)));
const temporary = await mkdtemp(join(tmpdir(), "agentic editor "));
const profile = join(temporary, "profile");
const folder = join(temporary, "workspace");
const file = join(folder, "fixture.txt");
class DebuggerUnavailable extends Error {}
const original = "Before editing";
const saved = "Saved from the installed app — café";
await mkdir(folder);
await writeFile(file, original);

async function visit(expected, edit) {
  const server = createServer().listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address();
  await new Promise((done) => server.close(done));
  const endpoint = `http://127.0.0.1:${port}`;
  await rm(join(profile, "webview-ready"), { force: true });
  const child = spawn(resolve(executable), [], {
    env: {
      ...launchEnv,
      AGENTIC_COMMAND_SMOKE_PROFILE: profile,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
    windowsHide: true,
    stdio: ["ignore", "ignore", "inherit"],
  });
  const exited = once(child, "exit");
  void exited.catch(() => {});
  let browser;
  try {
    const deadline = Date.now() + 45000;
    while (!(await fetch(endpoint + "/json/version").catch(() => null))?.ok) {
      if (child.exitCode !== null || child.signalCode !== null) throw new Error(`App exited before debugging became available: ${child.exitCode}`);
      if (Date.now() > deadline) {
        const ready = await readFile(join(profile, "webview-ready"), "utf8").catch(() => "");
        if (ready === "ready\n") throw new DebuggerUnavailable("WebView2 rendered the app but did not expose its debugging endpoint.");
        throw new Error("App startup did not produce the WebView readiness marker.");
      }
      await Promise.race([exited, wait(100)]);
    }
    browser = await chromium.connectOverCDP(endpoint, { timeout: 10000 });
    const context = browser.contexts()[0];
    const page = context.pages()[0] ?? await context.waitForEvent("page", { timeout: 10000 });
    await page.waitForFunction(() => document.querySelector("#terminal-start")?.disabled === false, null, { timeout: 10000 });
    await page.locator("#files-tab").click();
    await page.locator("#workspace-pick").click();
    await run("pwsh", ["-NoProfile", "-File", "scripts/select-installed-workspace.ps1", "-AppPid", String(child.pid), "-Folder", folder], { timeout: 30000 });
    try {
      await page.getByRole("button", { name: "fixture.txt", exact: true }).click({ timeout: 10000 });
    } catch (error) {
      const status = await page.evaluate(() => ({
        expectedFolder: document.querySelector("#workspace-name")?.textContent === "workspace",
        picking: document.querySelector("#workspace-pick")?.disabled,
        error: document.querySelector("#workspace-error:not([hidden])")?.textContent,
      }));
      throw new Error(`Could not open the disposable workspace file: ${JSON.stringify(status)}`, { cause: error });
    }
    await page.waitForFunction((text) => document.querySelector(".monaco-editor .view-lines")?.textContent.replace(/\u00a0/g, " ").includes(text), expected, { timeout: 10000 });
    if (edit) {
      await page.locator(".monaco-editor textarea").focus();
      await page.keyboard.press("Control+a");
      await page.keyboard.insertText(saved);
      await page.locator("[data-editor-save]").click({ timeout: 10000 });
      await page.waitForFunction(() => document.querySelector("[data-editor-message]")?.textContent === "Saved", null, { timeout: 10000 });
      if (await readFile(file, "utf8") !== saved) throw new Error("Installed editor did not save the expected UTF-8 bytes");
    }
  } finally {
    try { await browser?.close(); } finally {
      if (child.exitCode === null && child.signalCode === null) child.kill();
      await exited;
    }
  }
}

try {
  await visit(original, true);
  await visit(saved, false);
  console.log("Native Windows folder picker and editor saved and reopened UTF-8 after relaunch");
} catch (error) {
  if (!(error instanceof DebuggerUnavailable) || process.env.GITHUB_ACTIONS !== "true") throw error;
  console.error(error.message);
  process.exitCode = 77;
} finally {
  await rm(temporary, { recursive: true, force: true, maxRetries: 7, retryDelay: 200 });
}
