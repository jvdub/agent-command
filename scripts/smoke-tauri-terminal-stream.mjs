import { chromium } from "@playwright/test";
import { mkdtemp, rm } from "node:fs/promises";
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
  console.log("Native WebView2 received terminal output and exit code through generated channel binding");
} finally {
  await browser?.close();
  if (child.exitCode === null) {
    child.kill();
    await once(child, "exit");
  }
  await rm(profile, { recursive: true, force: true, maxRetries: 7, retryDelay: 200 });
}
