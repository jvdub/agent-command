import { Channel } from "@tauri-apps/api/core";
import { commands, type HarnessId, type LaunchRequest, type ProfileTheme, type Snapshot_Deserialize } from "./generated/bindings.ts";
import { getCurrentWindow } from "@tauri-apps/api/window";

async function unwrap<T>(result: Promise<{ status: "ok"; data: T } | { status: "error"; error: unknown }>): Promise<T> {
  const response = await result;
  if (response.status === "error") throw response.error;
  return response.data;
}

export function getNativeHealth() {
  return unwrap(commands.health(null));
}

export const nativeProfile = {
  preferences: () => unwrap(commands.profileGetPreferences()),
  select: (sessionId: number | null) => unwrap(commands.profileSetSelected(sessionId)),
  setTheme: (theme: ProfileTheme) => unwrap(commands.profileSetTheme(theme)),
  history: (sessionId: number) => unwrap(commands.profileGetHistory(sessionId)),
};

export const nativeWorkspace = {
  read: (id: number, relative: string) => unwrap(commands.editorOpen(id, relative)),
  save: async (id: number, relative: string, expected: string, content: string) => {
    await unwrap(commands.editorSave(id, relative, expected, content));
  },
  resolveLink: (id: number, target: string) => unwrap(commands.editorResolveLink(id, target)),
  pick: () => unwrap(commands.workspacePick()),
  forSession: (sessionId: number) => unwrap(commands.workspaceForSession(sessionId)),
  list: (id: number, relative: string) => unwrap(commands.workspaceList(id, relative)),
};

export const nativeGit = {
  changes: (id: number) => unwrap(commands.gitChanges(id)),
  target: (id: number, process: number) => unwrap(commands.gitTarget(id, process)),
  send: (id: number, process: number, input: string) => unwrap(commands.gitSend(id, process, input)),
};

export const nativeDesktop = {
  listenMenu: (handler: (action: string) => void) => getCurrentWindow().listen<string>("desktop-menu-action", ({ payload }) => handler(payload)),
  pickLauncher: () => unwrap(commands.desktopPickLauncher()),
  setHarnessOverride: (harness: HarnessId, path: string | null) => unwrap(commands.desktopSetHarnessOverride(harness, path)),
  readClipboard: () => unwrap(commands.desktopReadClipboard()),
  writeClipboard: (text: string) => unwrap(commands.desktopWriteClipboard(text)),
  openUrl: (url: string) => unwrap(commands.desktopOpenUrl(url)),
};

export const nativeGateway = {
  status: () => unwrap(commands.gatewayStatus()),
  save: (endpoint: string, key: string) => unwrap(commands.gatewaySave(endpoint, key)),
  remove: () => unwrap(commands.gatewayRemove()),
  models: (endpoint: string) => unwrap(commands.gatewayModels(endpoint)),
  codexModels: (directory: string) => unwrap(commands.codexModels(directory)),
};

export const nativeTerminal = {
  defaults: () => unwrap(commands.terminalDefaults()),
  pickDirectory: () => unwrap(commands.terminalPickDirectory()),
  start: (request: LaunchRequest, label: string | null) => unwrap(commands.terminalStart(request, label)),
  openManual: (ownerId: number, cols: number, rows: number) => unwrap(commands.terminalOpenManual(ownerId, cols, rows)),
  restart: (id: number, cols: number, rows: number) => unwrap(commands.terminalRestart(id, cols, rows)),
  close: (id: number) => unwrap(commands.terminalClose(id)),
  write: (sessionId: number, input: string) => unwrap(commands.terminalInput(sessionId, input)),
  resize: (sessionId: number, cols: number, rows: number) => unwrap(commands.terminalResize(sessionId, cols, rows)),
  list: () => unwrap(commands.terminalList()),
  cancelRead: (processId: number) => unwrap(commands.terminalCancelRead(processId)),
  read: (sessionId: number, cursor: string) => new Promise<Snapshot_Deserialize>((resolve, reject) => {
    const output = new Channel<Snapshot_Deserialize>(resolve);
    void unwrap(commands.terminalRead(sessionId, cursor, output)).catch(reject);
  }),
  stop: (sessionId: number) => unwrap(commands.terminalStop(sessionId)),
};
