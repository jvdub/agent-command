import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { setTimeout as wait } from "node:timers/promises";

const [, , binary] = process.argv;
if (!binary || process.platform !== "linux") {
  throw new Error("Usage on Linux: node scripts/smoke-managed-worker-lifetime.mjs BINARY");
}
const cwd = await mkdtemp(join(tmpdir(), "agentic-worker-"));
const child = spawn(resolve(binary), ["--managed-worker-helper"], { cwd, stdio: ["pipe", "pipe", "inherit"] });
const output = [];
child.stdout.on("data", (chunk) => output.push(chunk));
const closed = once(child, "close");
let descendants;
try {
  child.stdin.write(JSON.stringify({
    program: "/bin/sh",
    args: ["-c", "sleep 120 & echo \"$$ $!\" > fixture-pids; wait"],
    cwd,
    timeout: { secs: 60, nanos: 0 },
  }) + "\n");
  for (let count = 0; count < 200; count += 1) {
    const pids = await readFile(join(cwd, "fixture-pids"), "utf8").catch(() => "");
    if (/^\d+ \d+\s*$/.test(pids)) {
      descendants = pids.trim().split(" ").map(Number);
      break;
    }
    await wait(25);
  }
  if (!descendants) throw new Error("Fixture worker did not start its child");
  // EOF is exactly what the helper observes when the desktop app is killed.
  child.stdin.end();
  const result = await Promise.race([closed, wait(8000, null, { ref: false })]);
  if (result?.[0] !== 0 || JSON.parse(Buffer.concat(output)).state !== "Cancelled") {
    throw new Error("Helper did not report cancellation after the lifetime pipe closed");
  }
  for (const pid of descendants) {
    const stat = await readFile(`/proc/${pid}/stat`, "utf8").catch(() => "");
    if (stat && !stat.slice(stat.lastIndexOf(")") + 2).startsWith("Z")) {
      throw new Error("A worker process survived lifetime pipe closure");
    }
  }
  console.log("Linux worker lifetime EOF stopped the worker and its child");
} finally {
  child.stdin.destroy();
  if (child.exitCode === null) await closed.catch(() => {});
  await rm(cwd, { recursive: true, force: true });
}
