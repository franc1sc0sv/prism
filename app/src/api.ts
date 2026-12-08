// Data access. Inside Tauri it calls the Rust side, which talks to the daemon.
// In a plain browser (UI work without Tauri) it reads a sample snapshot instead.

import type { ActionPreview, HistoryPoint, Snapshot } from "./types";

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (inTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<T>(cmd, args);
  }
  return mock<T>(cmd, args);
}

export const api = {
  snapshot: () => call<Snapshot>("snapshot"),
  /** Tells the daemon a window is visible so it samples every 2 s. */
  visible: () => call<boolean>("visible"),
  history: (since: number, until?: number) => call<HistoryPoint[]>("history", { since, until }),
  act: (params: Record<string, unknown>) => call<ActionPreview>("act", { params }),
};

async function mock<T>(cmd: string, _args?: Record<string, unknown>): Promise<T> {
  if (cmd === "snapshot") {
    const res = await fetch("/sample-snapshot.json");
    return (await res.json()) as T;
  }
  if (cmd === "history") {
    // Optional fixture for UI work; absent in real builds.
    const res = await fetch("/sample-history.json").catch(() => null);
    return (res?.ok ? await res.json() : []) as T;
  }
  if (cmd === "act") return { action: "preview", preview: [] } as T;
  return true as T;
}
