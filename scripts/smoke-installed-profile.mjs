import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { access, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { homedir, release, type } from "node:os";
import { isAbsolute, join, resolve } from "node:path";
import { setTimeout as wait } from "node:timers/promises";

const [, , executable] = process.argv;
if (!executable || process.env.GITHUB_ACTIONS !== "true" || !["win32", "linux"].includes(process.platform)) {
  throw new Error("Run this check with an installed executable on a fresh GitHub Actions runner");
}
const windows = process.platform === "win32";
const appData = windows ? process.env.APPDATA : process.env.XDG_DATA_HOME || join(homedir(), ".local", "share");
const config = windows ? process.env.APPDATA : process.env.XDG_CONFIG_HOME || join(homedir(), ".config");
if (!appData || !config || !isAbsolute(appData) || !isAbsolute(config)) {
  throw new Error("Expected absolute default profile roots");
}

const tauri = join(appData, "com.jvdub.agentic-command.tauri");
const electron = join(config, "agentic-command");
for (const profile of [tauri, electron]) {
  try {
    await access(profile);
    throw new Error("The clean-runner profile check requires both profile directories to be absent");
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
  }
}
await mkdir(electron, { recursive: true });
await writeFile(join(electron, "sessions.json"), JSON.stringify({
  sessions: [{ id: "isolation-fixture", name: "Existing Electron session fixture" }],
}), { flag: "wx" });

async function snapshot() {
  const files = (await readdir(electron)).sort();
  return JSON.stringify(await Promise.all(files.map(async (name) =>
    [name, createHash("sha256").update(await readFile(join(electron, name))).digest("hex")],
  )));
}
const before = await snapshot();
const env = { ...process.env };
delete env.AGENTIC_COMMAND_SMOKE_PROFILE;
delete env.AGENTIC_COMMAND_PROFILE_SMOKE;
delete env.AGENTIC_COMMAND_TERMINAL_STREAM_SMOKE;
const binary = resolve(executable);

for (let launch = 1; launch <= 2; launch += 1) {
  const log = join(tauri, "agentic-command.log");
  const previous = await readFile(log, "utf8").catch(() => "");
  const child = spawn(binary, [], { env, windowsHide: true, stdio: "inherit" });
  const exited = once(child, "exit");
  try {
    const deadline = Date.now() + 30000;
    while (true) {
      const current = await readFile(log, "utf8").catch(() => "");
      if (current.length > previous.length && current.slice(previous.length).includes('"event":"startup"')) break;
      if (child.exitCode !== null || child.signalCode !== null || Date.now() > deadline) {
        throw new Error(`Installed app did not initialize its default profile on launch ${launch}`);
      }
      await Promise.race([exited, wait(50)]);
    }
    if (await snapshot() !== before) throw new Error("The Electron profile fixture changed");
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill();
    await exited;
  }
}
console.log(JSON.stringify({
  os: type(), version: release(), architecture: process.arch,
  defaultProfileLaunches: 2, electronFixtureUnchanged: true,
}));
