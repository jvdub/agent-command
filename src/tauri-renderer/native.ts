import { invoke } from "@tauri-apps/api/core";

export interface Health {
  ready: boolean;
}

export function getNativeHealth(): Promise<Health> {
  return invoke<Health>("health");
}

interface TerminalDefaults {
  program: string;
  directory: string;
}

interface LaunchRequest extends TerminalDefaults {
  args: string[];
  cols: number;
  rows: number;
}

interface TerminalSnapshot {
  output: number[];
  outputDropped: boolean;
  exitCode: number | null;
}

export const nativeTerminal = {
  defaults: () => invoke<TerminalDefaults>("terminal_defaults"),
  start: (request: LaunchRequest) => invoke<void>("terminal_start", { request }),
  write: (input: string) => invoke<void>("terminal_input", { input }),
  resize: (cols: number, rows: number) => invoke<void>("terminal_resize", { cols, rows }),
  poll: () => invoke<TerminalSnapshot>("terminal_poll"),
  stop: () => invoke<void>("terminal_stop"),
};
