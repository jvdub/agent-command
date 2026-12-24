import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { delimiter, join, resolve } from "node:path";
import { setTimeout as wait } from "node:timers/promises";

const [, , binary, mode] = process.argv;
if (!binary || (mode !== undefined && mode !== "--unavailable")) {
  throw new Error("Usage: node scripts/smoke-tauri-profile.mjs BINARY [--unavailable]");
}

const unavailable = mode === "--unavailable";
const profile = await mkdtemp(join(tmpdir(), "agentic profile smoke "));
const marker = join(profile, "profile-smoke-ready");
const diagnostics = join(profile, "profile-smoke-error");
const harnessDirectory = join(profile, "CLI fixtures");
const windows = process.platform === "win32";

async function createHarnessFixtures() {
  await mkdir(harnessDirectory);
  for (const name of ["alpha", "beta"]) {
    const directory = join(profile, "Explorer " + name);
    await mkdir(directory);
    await writeFile(join(directory, name + ".txt"), name + " file");
  }
  for (const name of ["codex", "claude", "opencode"]) {
    const executable = join(harnessDirectory, name + (windows ? ".cmd" : ""));
    const source = windows ? "@echo CLI-HARNESS-READY-%~n0\r\n@echo CLI-HARNESS-ARGS-%*\r\n@pause\r\n"
      : `#!/bin/sh\nprintf 'CLI-HARNESS-READY-${name}\\n'\nread -r line\n`;
    await writeFile(executable, source, { mode: 0o700 });
  }
}
const environment = Object.fromEntries(Object.entries(process.env).filter(([name]) => name.toUpperCase() !== "PATH"));
environment.PATH = [harnessDirectory, process.env.PATH].join(delimiter);

async function launch(phase) {
  await rm(marker, { force: true });
  await rm(diagnostics, { force: true });
  const app = spawn(resolve(binary), [], {
    env: {
      ...environment,
      AGENTIC_COMMAND_SMOKE_PROFILE: profile,
      AGENTIC_REDACTION_TEST: "private-diagnostic-environment",
      AGENTIC_COMMAND_PROFILE_SMOKE: phase,
      AGENTIC_COMMAND_DISABLE_HISTORY_PROTECTION: unavailable ? "1" : "0",
    },
    stdio: "inherit",
    windowsHide: true,
  });
  const closed = once(app, "exit");
  let closedCode;
  void closed.then(([code]) => { closedCode = code; }, () => {});
  const deadline = Date.now() + 65000;
  try {
    while (closedCode === undefined) {
      const failure = await readFile(diagnostics, "utf8").catch(() => "");
      if (failure) throw new Error(failure);
      if (Date.now() >= deadline) throw new Error(`Profile smoke did not close after ${phase}`);
      await Promise.race([closed, wait(50)]);
    }
    const ready = await readFile(marker, "utf8").catch(() => "");
    if (closedCode !== 0 || ready !== "ready\n") {
      throw new Error(`Profile smoke ${phase} exited with code ${closedCode} before succeeding`);
    }
  } finally {
    if (app.exitCode === null && app.signalCode === null) {
      app.kill();
      await closed.catch(() => undefined);
    }
  }
}

async function verifyDiagnostics() {
  const files = (await readdir(profile)).filter((name) => /^agentic-command\.log(?:\.\d+)?$/.test(name));
  const contents = (await Promise.all(files.map((file) => readFile(join(profile, file), "utf8")))).join("");
  for (const marker of [
    "private-diagnostic-environment", "private-terminal-profile-fixture",
    "missing-diagnostic-fixture-06ad7344", "Private diagnostic label", "Profile alpha",
  ]) {
    if (contents.includes(marker)) throw new Error("Sensitive diagnostic content persisted");
  }
  const events = contents.trim().split("\n").map((line) => JSON.parse(line));
  for (const kind of ["startup", "session_started", "session_launch_failed", "session_stopped", "shutdown"]) {
    if (!events.some(({ event }) => event === kind)) throw new Error(`Missing diagnostic event ${kind}`);
  }
  if (!events.some(({ event, operation, reason }) => event === "ipc_failed" && operation === "start" && reason)) {
    throw new Error("Missing structured IPC failure");
  }
}

try {
  await createHarnessFixtures();
  await launch("write");
  const json = await readFile(join(profile, "sessions.json"), "utf8");
  if (json.includes("private-terminal-profile-fixture")) {
    throw new Error("Private terminal output leaked into the profile");
  }
  const document = JSON.parse(json);
  const alpha = document.sessions.find(({ label }) => label === "Profile alpha");
  if (document.preferences.selectedSessionId !== alpha?.id || document.preferences.theme !== "dark") {
    throw new Error("The selected session or theme was not written before shutdown");
  }
  if (!alpha || Boolean(alpha.protectedHistory) === unavailable) {
    throw new Error("Persisted history did not match protection availability");
  }
  if (windows) {
    // Model a saved session whose versioned Codex Desktop executable was removed by an update.
    const beta = document.sessions.find(({ label }) => label === "Profile beta");
    beta.launch.program = join(profile, "WindowsApps", "OpenAI.Codex_old", "app", "resources", "codex.exe");
    beta.launch.args = ["resume", "--last"];
    await writeFile(join(profile, "sessions.json"), JSON.stringify(document));
  }
  await launch(unavailable ? "restore-unprotected" : "restore");
  await verifyDiagnostics();
  console.log(`Relaunch restored stopped sessions and preferences with history protection ${unavailable ? "unavailable" : "available"}`);
} finally {
  await rm(profile, { recursive: true, force: true, maxRetries: 7, retryDelay: 200 });
}
