import { chromium } from "@playwright/test";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { resolve, join } from "node:path";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:net";
import { setTimeout as wait } from "node:timers/promises";

const server = createServer().listen(0, "127.0.0.1");
await once(server, "listening");
const port = server.address().port;
await new Promise((resolve) => server.close(resolve));
const profile = await mkdtemp(join(tmpdir(), "tauri stream smoke "));
const child = spawn(resolve("src-tauri/target/release/agentic-command.exe"), [], {
  windowsHide: true,
  env: {
    ...process.env,
    AGENTIC_COMMAND_SMOKE_PROFILE: profile,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=" + port,
  },
  stdio: "inherit",
});
let browser;
try {
  for (let attempt = 0; attempt < 100; ++attempt) {
    const ready = await fetch("http://127.0.0.1:" + port + "/json/version").catch(() => null);
    if (ready?.ok) break;
    if (child.exitCode !== null) throw new Error("Tauri exited before WebView2 became ready");
    await wait(100);
  }
  browser = await chromium.connectOverCDP("http://127.0.0.1:" + port, { timeout: 10000 });
  const context = browser.contexts()[0];
  const page = context.pages()[0] ?? await context.waitForEvent("page");
  await page.locator("#native-status").getByText("Desktop host ready").waitFor();
  const script = [
    "[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false)",
    "[Console]::WriteLine('frame ' + [char]::ConvertFromUtf32(128512))",
    "1..8 | ForEach-Object { [Console]::WriteLine('numbered-' + $_) }",
    "$null = Read-Host 'continue'",
    "exit 29",
  ].join("; ");
  const terminalRows = page.locator(".xterm-rows");
  const symbol = "frame " + String.fromCodePoint(128512);
  await page.locator("#terminal-launcher").click();
  await page.getByRole("button", { name: /Shell \/ custom/ }).click();
  await page.locator("#terminal-args").fill(JSON.stringify(["-NoProfile", "-Command", script]));
  await page.locator("#terminal-start").click();
  await terminalRows.getByText("numbered-8").waitFor();
  await page.reload({ waitUntil: "domcontentloaded" });
  await terminalRows.getByText("numbered-8").waitFor();
  await page.locator("#terminal textarea").press("Enter");
  await page.locator("#native-status").getByText("Exited with code 29").waitFor();
  const screen = (await terminalRows.textContent()).replace(/\u00a0/g, " ");
  if (!screen.includes(symbol)) throw new Error("Unicode PTY output was not rendered");
  let last = -1;
  for (let frame = 1; frame <= 8; frame++) {
    const marker = "numbered-" + frame;
    const index = screen.indexOf(marker);
    if (index <= last || screen.indexOf(marker, index + marker.length) !== -1) {
      throw new Error("Replayed terminal rows are missing, duplicated, or out of order");
    }
    last = index;
  }

  const burst = [
    "$originalWidth = [Console]::WindowWidth",
    "$key = ''",
    "1..100 | ForEach-Object {",
    "  [Console]::WriteLine('burst-' + $_)",
    "  while ([Console]::KeyAvailable) { $key = [Console]::ReadKey($true).KeyChar }",
    "  Start-Sleep -Milliseconds 20",
    "}",
    "[Console]::WriteLine('received-key-' + $key)",
    "if ([Console]::WindowWidth -ne $originalWidth) { [Console]::WriteLine('resize-observed') }",
    "exit 31",
  ].join("\n");
  await page.locator("#terminal-launcher").click();
  await page.getByRole("button", { name: /Shell \/ custom/ }).click();
  await page.locator("#terminal-args").fill(JSON.stringify(["-NoProfile", "-Command", burst]));
  await page.locator("#terminal-start").click();
  await terminalRows.getByText("burst-1", { exact: true }).waitFor();
  await page.setViewportSize({ width: 840, height: 700 });
  await page.locator("#terminal textarea").press("x");
  await page.locator("#native-status").getByText("Exited with code 31").waitFor();
  await terminalRows.getByText("burst-100", { exact: true }).waitFor();
  await terminalRows.getByText("received-key-x", { exact: true }).waitFor();
  await terminalRows.getByText("resize-observed", { exact: true }).waitFor();

  const trigger = join(profile, "start-overflow");
  const complete = join(profile, "overflow-complete");
  const quote = (path) => "'" + path.replaceAll("'", "''") + "'";
  const overflow = [
    "[Console]::WriteLine('waiting-for-overflow')",
    `while (-not [IO.File]::Exists(${quote(trigger)})) { Start-Sleep -Milliseconds 20 }`,
    "1..4000 | ForEach-Object { [Console]::WriteLine(('filler-{0:D4}-{1}' -f $_, ('x' * 72))) }",
    "[Console]::WriteLine('overflow-tail')",
    `[IO.File]::WriteAllText(${quote(complete)}, 'ready')`,
    "$null = Read-Host 'finish'",
    "exit 37",
  ].join("; ");
  await page.locator("#terminal-launcher").click();
  await page.getByRole("button", { name: /Shell \/ custom/ }).click();
  await page.locator("#terminal-args").fill(JSON.stringify(["-NoProfile", "-Command", overflow]));
  await page.locator("#terminal-start").click();
  await terminalRows.getByText("waiting-for-overflow", { exact: true }).waitFor();
  const cdp = await context.newCDPSession(page);
  await cdp.send("Emulation.setScriptExecutionDisabled", { value: true });
  try {
    await page.reload({ waitUntil: "domcontentloaded" });
    await writeFile(trigger, "start");
    const deadline = Date.now() + 15000;
    while (await readFile(complete, "utf8").catch(() => "") !== "ready") {
      if (Date.now() >= deadline) throw new Error("Overflow fixture did not produce enough output");
      await wait(25);
    }
  } finally {
    await cdp.send("Emulation.setScriptExecutionDisabled", { value: false });
    await cdp.detach();
  }
  await page.reload({ waitUntil: "domcontentloaded" });
  const terminalStatus = page.locator("#native-status");
  await terminalStatus.getByText("Running (output resynced)").waitFor({ timeout: 7000 }).catch(async (error) => {
    throw new Error(`Overflow did not resync. Native status: ${await terminalStatus.textContent()}`, { cause: error });
  });
  await terminalRows.getByText("overflow-tail", { exact: true }).waitFor();
  await page.locator("#terminal textarea").press("Enter");
  await page.locator("#native-status").getByText("Exited with code 37").waitFor();
  console.log("WebView2 verified Unicode, ordered replay, responsive streaming, overflow resync, and exit codes");
} finally {
  await browser?.close();
  if (child.exitCode === null) {
    child.kill();
    await once(child, "exit");
  }
  await rm(profile, { recursive: true, force: true, maxRetries: 7, retryDelay: 200 });
}
