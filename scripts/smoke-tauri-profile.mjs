import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as wait } from "node:timers/promises";

const [, , binary, mode] = process.argv;
if (!binary || (mode !== undefined && mode !== "--unavailable")) {
  throw new Error("Usage: node scripts/smoke-tauri-profile.mjs BINARY [--unavailable]");
}

const unavailable = mode === "--unavailable";
const profile = await mkdtemp(join(tmpdir(), "agentic profile smoke "));
const marker = join(profile, "profile-smoke-ready");
const diagnostics = join(profile, "profile-smoke-error");

async function launch(phase) {
  await rm(marker, { force: true });
  await rm(diagnostics, { force: true });
  const app = spawn(resolve(binary), [], {
    env: {
      ...process.env,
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
  const repo = join(profile, "Shape repository");
  await mkdir(repo);
  const git = (...args) => execFileSync("git", args, { cwd: repo, stdio: "pipe" });
  git("init", "-q");
  await writeFile(join(repo, "CONTEXT.md"), "Baseline domain vocabulary\n");
  git("add", "CONTEXT.md");
  git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "-qm", "Baseline");
  await writeFile(join(repo, "CONTEXT.md"), "Initial reviewed vocabulary\n");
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
  const graphPath = join(profile, 'work-graphs.json');
  const graph = await readFile(graphPath, 'utf8');
  const runsPath = join(profile, 'managed-runs.json');
  const runs = await readFile(runsPath, 'utf8');
  if (runs.includes('shape-private-conversation') || runs.includes('Initial reviewed vocabulary')) {
    throw new Error('Raw Shape evidence leaked into the Managed Run profile');
  }
  const executionsPath = join(profile, "managed-executions.json");
  const executions = await readFile(executionsPath, "utf8");
  const [execution] = JSON.parse(executions).executions;
  if (execution?.status !== "succeeded"
      || await readFile(join(execution.config.worktree, "fixture.txt"), "utf8") !== "managed-worker-fixture"
      || git("show", "HEAD:CONTEXT.md").toString() !== "Baseline domain vocabulary\n") {
    throw new Error("Worker output or original Git revision did not match expectations");
  }
  const evidenceDirectory = join(profile, "protected-worker-evidence");
  const evidenceFiles = (await readdir(evidenceDirectory).catch((error) => {
    if (error.code === "ENOENT") return [];
    throw error;
  })).filter((name) => name.endsWith(".sealed"));
  if (unavailable ? evidenceFiles.length !== 0 : evidenceFiles.length !== 2) {
    throw new Error("Worker evidence persisted contrary to protection availability");
  }
  const sealedEvidence = await Promise.all(evidenceFiles.map((name) => readFile(join(evidenceDirectory, name))));
  if (executions.includes("managed-worker-fixture")
      || sealedEvidence.some((file) => file.includes("managed-worker-fixture"))) {
    throw new Error("Raw worker output leaked into the Managed Run profile");
  }
  await launch(unavailable ? "restore-unprotected" : "restore");
  if (graph !== await readFile(graphPath, 'utf8')) throw new Error('Graph changed across restart');
  if (runs !== await readFile(runsPath, 'utf8')) throw new Error('Managed Runs changed across restart');
  if (executions !== await readFile(executionsPath, 'utf8')) throw new Error('Executions changed across restart');
  await verifyDiagnostics();
  console.log(`Relaunch restored stopped sessions and preferences with history protection ${unavailable ? "unavailable" : "available"}`);
} finally {
  await rm(profile, { recursive: true, force: true, maxRetries: 7, retryDelay: 200 });
}
