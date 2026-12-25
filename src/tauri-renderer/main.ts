import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import "../renderer/styles.css";
import "./terminal.css";
import { TERMINAL_OPTIONS } from "../renderer/constants.js";
import { createDesktopControls } from "./desktopControls";
import { bindAppSettings, harnessNames } from "./appSettings";
import { bindModelConnection } from "./modelConnection";
import { createWorkspaceBrowser } from "./workspaceBrowser";
import { editorLinks } from "./editorLink";
import { parseLaunchArguments } from "./launchArguments";
import { getNativeHealth, nativeProfile, nativeTerminal } from "./native";
import type { CliHarness_Serialize as CliHarness, HarnessId, SessionSummary_Serialize as SessionSummary } from "./generated/bindings";

const workspace = createWorkspaceBrowser(() => terminal.focus());
const mount = document.querySelector<HTMLElement>("#terminal");
const status = document.querySelector<HTMLElement>("#native-status");
const form = document.querySelector<HTMLFormElement>("#terminal-launch");
const program = document.querySelector<HTMLInputElement>("#terminal-program");
const harness = document.querySelector<HTMLSelectElement>("#terminal-harness");
const args = document.querySelector<HTMLInputElement>("#terminal-args");
const directory = document.querySelector<HTMLInputElement>("#terminal-directory");
const start = document.querySelector<HTMLButtonElement>("#terminal-start");
const stop = document.querySelector<HTMLButtonElement>("#terminal-stop");
const agent = document.querySelector<HTMLInputElement>("#terminal-agent");
const label = document.querySelector<HTMLInputElement>("#terminal-label");
const picker = document.querySelector<HTMLSelectElement>("#terminal-sessions");
const manual = document.querySelector<HTMLButtonElement>("#terminal-manual");
const restart = document.querySelector<HTMLButtonElement>("#terminal-restart");
const close = document.querySelector<HTMLButtonElement>("#terminal-close");
const sessionList = document.querySelector<HTMLElement>("#session-list")!;
const sessionListEmpty = document.querySelector<HTMLElement>("#session-list-empty")!;
const emptyTerminal = document.querySelector<HTMLElement>("#terminal-empty")!;
const sessionTitle = document.querySelector<HTMLElement>("#selected-session-title")!;
const harnessCards = document.querySelector<HTMLElement>("#harness-cards")!;
const advanced = document.querySelector<HTMLDetailsElement>("#terminal-advanced")!;
const launchError = document.querySelector<HTMLElement>("#terminal-launch-error")!;
const browse = document.querySelector<HTMLButtonElement>("#terminal-browse")!;
if (!mount || !status || !form || !program || !harness || !args || !directory || !start || !stop ||
    !agent || !label || !picker || !manual || !restart || !close) {
  throw new Error("Terminal view could not mount");
}

let terminal: Terminal;
let fit: FitAddon;

let active = false;
let generation = 0;
let sessionId: number | null = null;
let selectedId: number | null = null;
let selectionRequest = 0;
let selectionWrite = Promise.resolve<unknown>(undefined);
let records: SessionSummary[] = [];
let busy = false;
let ready = false;
let shellProgram = "";
const reads = new Map<number, Promise<unknown>>();
const cancelingReads = new Set<number>();
let cursor = "0";
let decoder = new TextDecoder();
let pendingInput = "";
let writing = false;
const MAX_PENDING_INPUT = 64 * 1024;
const INPUT_CHUNK_SIZE = 4096;
const desktop = createDesktopControls({
  mount,
  getTerminal: () => terminal,
  canWrite: () => active && !busy,
  sendInterrupt: () => onData("\x03"),
});

function showError(error: unknown) {
  const message = error && typeof error === "object" && "message" in error ? error.message : error;
  status!.textContent = String(message);
}

function setActive(running: boolean) {
  active = running;
  terminal.options.disableStdin = !running;
  if (!running) pendingInput = "";
  updateControls();
}

function updateControls() {
  const selection = records.find((record) => record.id === selectedId);
  const owner = records.find((record) => record.id === (selection?.ownerId ?? selection?.id));
  workspace.setSession(sessionId, Boolean(active && !busy && selection?.ownerId === null));
  start!.disabled = !ready || busy;
  picker!.disabled = busy || records.length === 0;
  manual!.disabled = busy || !owner?.isRunning;
  stop!.disabled = busy || !active;
  restart!.disabled = busy || !selection;
  close!.disabled = busy || !selection;
  sessionTitle.textContent = selection?.label ?? "Terminal";
  emptyTerminal.hidden = Boolean(selection);
  for (const button of sessionList.querySelectorAll<HTMLButtonElement>("button")) {
    const record = records.find(({ id }) => id === Number(button.dataset.id));
    button.disabled = busy;
    button.setAttribute("aria-current", String(record?.id === selectedId));
    button.dataset.running = String(Boolean(record?.isRunning));
    button.querySelector(".session-state")!.textContent = record?.isRunning ? "Running" : "Stopped";
  }
}

async function stream(current: number) {
  if (generation !== current || sessionId === null) return;
  const processId = sessionId;
  const view = terminal;
  const selection = selectionRequest;
  const previous = reads.get(processId);
  if (previous) await previous.catch(() => undefined);
  if (generation !== current) return;
  const read = nativeTerminal.read(processId, cursor);
  reads.set(processId, read);
  try {
    const snapshot = await read;
    if (generation !== current) return;
    if (snapshot.resync) {
      view.reset();
      decoder = new TextDecoder();
      view.writeln("[Terminal output exceeded the replay window. Replaying retained output.]");
      status!.textContent = "Running (output resynced)";
    }
    const exitCode = snapshot.exitCode ?? null;
    const ended = exitCode !== null || snapshot.stopped;
    const output = decoder.decode(new Uint8Array(snapshot.output), { stream: !ended });
    if (output) {
      await new Promise<void>((resolve) => view.write(output, resolve));
    }
    if (generation !== current) return;
    cursor = snapshot.nextCursor;
    if (ended) {
      const selection = records.find((record) => record.id === selectedId);
      if (selection) selection.isRunning = false;
      setActive(false);
      status!.textContent = snapshot.stopped ? "Stopped" : `Exited with code ${exitCode}`;
      return;
    }
  } catch (error) {
    if (generation === current) {
      const code = error && typeof error === "object" && "code" in error ? error.code : null;
      if (code === "streamReplaced") {
        window.setTimeout(() => void stream(current), 0);
      } else if (code === "notRunning" && !busy && selection === selectionRequest) {
        const ownerId = records.find((record) => record.id === selectedId)?.ownerId;
        try {
          const currentRecords = await nativeTerminal.list();
          if (generation === current && selection === selectionRequest) {
            setRecords(currentRecords);
            selectRecord(records.find((record) => record.id === ownerId) ?? records.at(-1));
          }
        } catch (failure) {
          if (generation === current && selection === selectionRequest) showError(failure);
        }
      } else {
        showError(error);
      }
    }
    return;
  } finally {
    if (reads.get(processId) === read) reads.delete(processId);
  }
  void stream(current);
}

function abandonRead(processId: number) {
  const pending = reads.get(processId);
  if (!pending || cancelingReads.has(processId)) return;
  // A remount must wait for both the old read and its cancellation before opening a newer read.
  const closed = Promise.allSettled([pending, nativeTerminal.cancelRead(processId)]);
  cancelingReads.add(processId);
  reads.set(processId, closed);
  void closed.then(() => {
    cancelingReads.delete(processId);
    if (reads.get(processId) === closed) reads.delete(processId);
  });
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

function onData(input: string) {
  if (!active || stop!.disabled) return;
  if (input.length + pendingInput.length > MAX_PENDING_INPUT) {
    showError("Terminal input buffer is full");
    return;
  }
  pendingInput += input;
  void flushInput();
}

function onResize({ cols, rows }: { cols: number; rows: number }) {
  if (!active || sessionId === null) return;
  const current = generation;
  void nativeTerminal.resize(sessionId, cols, rows).catch((error) => {
    if (current === generation) showError(error);
  });
}

function mountTerminal() {
  terminal?.dispose();
  terminal = new Terminal({
    ...TERMINAL_OPTIONS,
    disableStdin: true,
    linkHandler: { activate: desktop.activateLink },
  });
  fit = new FitAddon();
  terminal.loadAddon(fit);
  terminal.open(mount!);
  const view = terminal;
  terminal.registerLinkProvider({
    provideLinks(row, callback) {
      const text = view.buffer.active.getLine(row - 1)?.translateToString(true) ?? "";
      callback(editorLinks(text, row, workspace.openLink));
    },
  });
  desktop.attachTerminal(terminal);
  terminal.onData(onData);
  terminal.onResize(onResize);
  fit.fit();
}

function selectRecord(record: SessionSummary | undefined, focus = false) {
  selectionRequest++;
  const current = ++generation;
  if (sessionId !== null) abandonRead(sessionId);
  pendingInput = "";
  active = false;
  selectedId = record?.id ?? null;
  sessionId = record?.processId ?? null;
  workspace.followSession(record?.id ?? null, record?.directory ?? null);
  cursor = "0";
  decoder = new TextDecoder();
  mountTerminal();
  setActive(record?.isRunning ?? false);
  status!.textContent = !record
    ? "Desktop host ready"
    : record.isRunning
      ? "Running"
      : record.exitCode === null
        ? "Stopped"
        : `Exited with code ${record.exitCode}`;
  if (record) {
    sessionStorage.setItem("selected-terminal", String(record.id));
    picker!.value = String(record.id);
  } else {
    sessionStorage.removeItem("selected-terminal");
  }
  selectionWrite = selectionWrite
    .then(() => nativeProfile.select(record?.id ?? null))
    .catch((error) => {
      if (generation === current) showError(error);
    });
  if (record?.isRunning) onResize({ cols: terminal.cols, rows: terminal.rows });
  if (focus) {
    workspace.returnToTerminal();
    if (record?.isRunning) terminal.focus();
  }
  if (sessionId !== null) void stream(current);
  else if (record) {
    void nativeProfile.history(record.id).then((history) => {
      if (generation === current && history.length) terminal.write(new Uint8Array(history));
    }, (error) => {
      if (generation === current) showError(error);
    });
  }
}

function setRecords(results: SessionSummary[]) {
  records = results;
  picker!.replaceChildren(...records.map((record) => {
    const owner = records.find(({ id }) => id === record.ownerId);
    return new Option(owner ? `${owner.label} / ${record.label}` : record.label, String(record.id));
  }));
  sessionList.replaceChildren(...records.map((record) => {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "session-row";
    button.dataset.id = String(record.id);
    button.dataset.manual = String(record.ownerId !== null);
    const dot = document.createElement("span");
    dot.className = "session-dot";
    dot.setAttribute("aria-hidden", "true");
    const name = document.createElement("span");
    name.className = "session-name";
    name.textContent = record.label;
    const state = document.createElement("span");
    state.className = "session-state";
    button.append(dot, name, state);
    button.title = record.label;
    button.addEventListener("click", () => void chooseRecord(record.id));
    return button;
  }));
  sessionListEmpty.hidden = records.length > 0;
  updateControls();
}

async function changeRecords(action: () => Promise<number | null>) {
  if (busy) return;
  selectionRequest++;
  busy = true;
  updateControls();
  try {
    const id = await action();
    setRecords(await nativeTerminal.list());
    selectRecord(records.find((record) => record.id === id) ?? records.at(-1), true);
  } catch (error) {
    // Restart may stop the old process before the new launch fails.
    try {
      setRecords(await nativeTerminal.list());
      const record = records.find((item) => item.id === selectedId);
      if ((record?.processId ?? null) !== sessionId) selectRecord(record);
      if (selectedId !== null) picker!.value = String(selectedId);
    } catch {
      // Preserve the operation's original error.
    }
    showError(error);
    if (!form!.hidden) {
      launchError.textContent = status!.textContent;
      launchError.hidden = false;
    }
  } finally {
    busy = false;
    updateControls();
  }
}

async function chooseRecord(id: number) {
  const target = records.find((record) => record.id === id);
  if (id !== selectedId && !workspace.prepareSessionChange(target?.directory ?? null)) {
    picker!.value = selectedId === null ? "" : String(selectedId);
    return;
  }
  workspace.setSession(null, false);
  const request = ++selectionRequest;
  const previousOwner = records.find((record) => record.id === id)?.ownerId;
  try {
    const fresh = await nativeTerminal.list();
    if (request !== selectionRequest || busy) return;
    setRecords(fresh);
    selectRecord(records.find((record) => record.id === id)
      ?? records.find((record) => record.id === previousOwner)
      ?? records.at(-1), true);
  } catch (error) {
    if (request !== selectionRequest || busy) return;
    picker!.value = selectedId === null ? "" : String(selectedId);
    updateControls();
    showError(error);
  }
}

mountTerminal();
new ResizeObserver(() => fit.fit()).observe(mount);
picker.addEventListener("change", () => void chooseRecord(Number(picker.value)));

function syncHarness() {
  models.selectHarness(harness!.value);
  for (const card of harnessCards.querySelectorAll<HTMLButtonElement>("button")) {
    card.setAttribute("aria-pressed", String(!card.disabled && card.dataset.harness === harness!.value));
  }
  const selected = harness!.selectedOptions[0];
  start!.textContent = harness!.value ? `Start ${selected.textContent}` : "Start session";
}

harness.addEventListener("change", () => {
  program.value = harness.selectedOptions[0]?.dataset.program || shellProgram;
  args.value = "";
  agent.checked = false;
  advanced.open = !harness.value;
  launchError.hidden = true;
  syncHarness();
});
program.addEventListener("input", () => {
  if (harness.value && program.value !== harness.selectedOptions[0]?.dataset.program) {
    harness.value = "";
    agent.checked = false;
    syncHarness();
  }
});

function addHarnessCard(id: HarnessId | "", name: string, executable: string | null, detail: string) {
  const card = document.createElement("button");
  card.className = "harness-card";
  card.type = "button";
  card.dataset.program = executable ?? "";
  card.dataset.harness = id;
  card.disabled = executable === null;
  const title = document.createElement("span");
  title.textContent = name;
  const description = document.createElement("small");
  description.textContent = detail;
  card.append(title, description);
  card.addEventListener("click", () => {
    harness!.value = id;
    harness!.dispatchEvent(new Event("change"));
  });
  harnessCards.append(card);
}

function renderHarnesses(harnesses: CliHarness[], initial = false) {
  const selected = harness!.value;
  harness!.replaceChildren(new Option("Custom command or shell", ""));
  harnessCards.replaceChildren();
  for (const cli of harnesses) {
    const option = new Option(harnessNames[cli.name], cli.name);
    option.dataset.program = cli.program ?? "";
    option.disabled = cli.program === null;
    harness!.add(option);
    addHarnessCard(cli.name, harnessNames[cli.name], cli.program, cli.program ? "Available" : "Unavailable");
  }
  addHarnessCard("", "Shell / custom", "", "Local terminal");
  const next = initial ? harnesses.find(cli => cli.program) : harnesses.find(cli => cli.name === selected);
  harness!.value = next?.program ? next.name : "";
  if (initial) harness!.dispatchEvent(new Event("change"));
  else {
    if (selected) program!.value = next?.program ?? shellProgram;
    syncHarness();
  }
}

const models = bindModelConnection();
void bindAppSettings(renderHarnesses).catch(showError);

browse.addEventListener("click", async () => {
  browse.disabled = true;
  try {
    const selected = await nativeTerminal.pickDirectory();
    if (selected) directory!.value = selected;
  } catch (error) {
    launchError.textContent = String(error);
    launchError.hidden = false;
  } finally { browse.disabled = false; }
});
document.querySelector("#terminal-launch-close")!.addEventListener("click", () => desktop.closeLauncher(true));
document.querySelector("#terminal-empty-launch")!.addEventListener("click", () => desktop.openLauncher());

form.addEventListener("submit", (event) => {
  event.preventDefault();
  if (start.disabled) return;
  launchError.hidden = true;
  let launchArgs: string[];
  try {
    launchArgs = parseLaunchArguments(args.value);
  } catch (error) {
    advanced.open = true;
    launchError.textContent = error instanceof Error ? error.message : String(error);
    launchError.hidden = false;
    args.focus();
    return;
  }
  if (!workspace.prepareSessionChange(directory.value)) return;
  void changeRecords(async () => {
    fit.fit();
    const managed = harness.value && program.value === harness.selectedOptions[0]?.dataset.program;
    const selection = managed ? models.selection() : { gateway: null, model: null };
    const created = await nativeTerminal.start({
      ...selection,
      agent: agent.checked,
      harness: managed ? harness.value as HarnessId : null,
      program: managed ? "" : program.value,
      args: launchArgs,
      directory: directory.value,
      cols: terminal.cols,
      rows: terminal.rows,
    }, label.value.trim() || (managed ? harness.selectedOptions[0]?.textContent : null) || null);
    desktop.closeLauncher();
    agent.checked = false;
    label.value = "";
    args.value = "";
    advanced.open = !harness.value;
    return created.id;
  });
});

stop.addEventListener("click", () => {
  const process = sessionId;
  const id = selectedId;
  if (process === null) return;
  void changeRecords(async () => { await nativeTerminal.stop(process); return id; });
});

restart.addEventListener("click", () => {
  const id = selectedId;
  if (id !== null) void changeRecords(async () => (await nativeTerminal.restart(id, terminal.cols, terminal.rows)).id);
});

close.addEventListener("click", () => {
  const record = records.find(({ id }) => id === selectedId);
  if (record && workspace.prepareSessionChange(null)) void changeRecords(async () => { await nativeTerminal.close(record.id); return record.ownerId; });
});

manual.addEventListener("click", () => {
  const record = records.find(({ id }) => id === selectedId);
  if (record && workspace.prepareSessionChange(record.directory)) void changeRecords(async () =>
    (await nativeTerminal.openManual(record.ownerId ?? record.id, terminal.cols, terminal.rows)).id);
});

void Promise.all([getNativeHealth(), nativeTerminal.defaults(), nativeTerminal.list(), nativeProfile.preferences()]).then(
  ([health, defaults, existing, preferences]) => {
    shellProgram = defaults.program;
    program.value = shellProgram;
    renderHarnesses(defaults.harnesses, true);
    directory.value = defaults.directory;
    ready = health.ready;
    desktop.initTheme(preferences.theme);
    status.textContent = ready ? "Desktop host ready" : "Desktop host unavailable";
    if (ready) {
      const previousId = Number(sessionStorage.getItem("selected-terminal"));
      setRecords(existing);
      selectRecord(records.find(({ id }) => id === previousId)
        ?? records.find(({ id }) => id === preferences.selectedSessionId)
        ?? records.at(-1));
    }
  },
  () => {
    status.textContent = "Desktop host unavailable";
  },
);
