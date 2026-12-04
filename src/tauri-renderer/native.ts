import { invoke } from "@tauri-apps/api/core";

export interface Health {
  ready: boolean;
}

export function getNativeHealth(): Promise<Health> {
  return invoke<Health>("health");
}
