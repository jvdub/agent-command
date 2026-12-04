import { Channel } from "@tauri-apps/api/core";
import { commands, type LaunchRequest, type Snapshot_Deserialize } from "./generated/bindings";

async function unwrap<T>(result: Promise<{ status: "ok"; data: T } | { status: "error"; error: unknown }>): Promise<T> {
  const response = await result;
  if (response.status === "error") throw response.error;
  return response.data;
}

export function getNativeHealth() {
  return unwrap(commands.health(null));
}

export const nativeTerminal = {
  defaults: () => unwrap(commands.terminalDefaults()),
  start: (request: LaunchRequest) => unwrap(commands.terminalStart(request)),
  write: (sessionId: number, input: string) => unwrap(commands.terminalInput(sessionId, input)),
  resize: (sessionId: number, cols: number, rows: number) => unwrap(commands.terminalResize(sessionId, cols, rows)),
  current: () => unwrap(commands.terminalCurrent()),
  read: (sessionId: number, cursor: string) => new Promise<Snapshot_Deserialize>((resolve, reject) => {
    const output = new Channel<Snapshot_Deserialize>(resolve);
    void unwrap(commands.terminalRead(sessionId, cursor, output)).catch(reject);
  }),
  stop: (sessionId: number) => unwrap(commands.terminalStop(sessionId)),
};
