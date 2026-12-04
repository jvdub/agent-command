import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import "../renderer/styles.css";
import "./terminal.css";
import { TERMINAL_OPTIONS } from "../renderer/constants.js";
import { getNativeHealth, nativeTerminal } from "./native";

const mount = document.querySelector<HTMLElement>("#terminal");
const status = document.querySelector<HTMLElement>("#native-status");
const form = document.querySelector<HTMLFormElement>("#terminal-launch");
const program = document.querySelector<HTMLInputElement>("#terminal-program");
const args = document.querySelector<HTMLInputElement>("#terminal-args");
const directory = document.querySelector<HTMLInputElement>("#terminal-directory");
const start = document.querySelector<HTMLButtonElement>("#terminal-start");
const stop = document.querySelector<HTMLButtonElement>("#terminal-stop");
if (!mount || !status || !form || !program || !args || !directory || !start || !stop) {
  throw new Error("Terminal view could not mount");
}

const terminal = new Terminal({
  ...TERMINAL_OPTIONS,
  disableStdin: true,
});
const fit = new FitAddon();
terminal.loadAddon(fit);
terminal.open(mount);
const observer = new ResizeObserver(() => fit.fit());
observer.observe(mount);

let active = false;
let generation = 0;
let sessionId: number | null = null;
let cursor = "0";
let decoder = new TextDecoder();
let pendingInput = "";
let writing = false;
const MAX_PENDING_INPUT = 64 * 1024;
const INPUT_CHUNK_SIZE = 4096;

function showError(error: unknown) {
  const message = error && typeof error === "object" && "message" in error ? error.message : error;
  status!.textContent = String(message);
}

function setActive(running: boolean) {
  active = running;
  terminal.options.disableStdin = !running;
  start!.disabled = running;
  stop!.disabled = !running;
  if (!running) pendingInput = "";
}

async function stream(current: number) {
  if (!active || generation !== current || sessionId === null) return;
  try {
    const snapshot = await nativeTerminal.read(sessionId, cursor);
    if (generation !== current) return;
    if (snapshot.resync) {
      terminal.reset();
      decoder = new TextDecoder();
      terminal.writeln("[Terminal output exceeded the replay window. Replaying retained output.]");
      status!.textContent = "Running (output resynced)";
    }
    const exitCode = snapshot.exitCode ?? null;
    const output = decoder.decode(new Uint8Array(snapshot.output), { stream: exitCode === null });
    if (output) {
      await new Promise<void>((resolve) => terminal.write(output, resolve));
    }
    if (generation !== current) return;
    cursor = snapshot.nextCursor;
    if (exitCode !== null) {
      setActive(false);
      status!.textContent = `Exited with code ${exitCode}`;
      return;
    }
    void stream(current);
  } catch (error) {
    if (generation === current) showError(error);
  }
}

async function flushInput() {
  if (writing || !active || sessionId === null) return;
  writing = true;
  const current = generation;
  const id = sessionId;
  try {
    while (active && generation === current && pendingInput) {
      let size = Math.min(pendingInput.length, INPUT_CHUNK_SIZE);
      const lastUnit = pendingInput.charCodeAt(size - 1);
      if (size < pendingInput.length && lastUnit >= 0xd800 && lastUnit <= 0xdbff) size--;
      const input = pendingInput.slice(0, size);
      pendingInput = pendingInput.slice(size);
      await nativeTerminal.write(id, input);
    }
  } catch (error) {
    if (generation === current) {
      pendingInput = "";
      showError(error);
    }
  } finally {
    writing = false;
    if (generation !== current && active && pendingInput) void flushInput();
  }
}

terminal.onData((input) => {
  if (!active || stop!.disabled) return;
  if (input.length + pendingInput.length > MAX_PENDING_INPUT) {
    showError("Terminal input buffer is full");
    return;
  }
  pendingInput += input;
  void flushInput();
});

terminal.onResize(({ cols, rows }) => {
  if (!active || sessionId === null) return;
  const current = generation;
  void nativeTerminal.resize(sessionId, cols, rows).catch((error) => {
    if (current === generation) showError(error);
  });
});

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (active || start.disabled) return;
  start.disabled = true;
  try {
    const launchArgs: unknown = JSON.parse(args.value);
    if (!Array.isArray(launchArgs) || launchArgs.some((arg) => typeof arg !== "string")) {
      throw new Error("Arguments must be a JSON array of strings");
    }
    fit.fit();
    sessionId = await nativeTerminal.start({
      program: program.value,
      args: launchArgs,
      directory: directory.value,
      cols: terminal.cols,
      rows: terminal.rows,
    });
    cursor = "0";
    decoder = new TextDecoder();
    terminal.reset();
    setActive(true);
    status.textContent = "Running";
    terminal.focus();
    void stream(++generation);
  } catch (error) {
    showError(error);
    setActive(false);
  }
});

stop.addEventListener("click", async () => {
  if (sessionId === null) return;
  stop.disabled = true;
  pendingInput = "";
  generation++;
  try {
    await nativeTerminal.stop(sessionId);
    setActive(false);
    status.textContent = "Stopped";
  } catch (error) {
    showError(error);
    stop.disabled = false;
    void stream(generation);
  }
});

void Promise.all([getNativeHealth(), nativeTerminal.defaults(), nativeTerminal.current()]).then(
  ([{ ready }, defaults, existingSession]) => {
    program.value = defaults.program;
    directory.value = defaults.directory;
    start.disabled = !ready;
    status.textContent = ready ? "Desktop host ready" : "Desktop host unavailable";
    if (ready && existingSession !== null) {
      sessionId = existingSession;
      setActive(true);
      status.textContent = "Reconnecting to terminal";
      void stream(++generation);
    }
  },
  () => {
    status.textContent = "Desktop host unavailable";
  },
);
