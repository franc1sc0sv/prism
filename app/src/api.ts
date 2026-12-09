// Data access. Inside Tauri it calls the Rust side, which talks to the daemon.
// In a plain browser (UI work without Tauri) it reads a sample snapshot instead.

import type { ActionPreview, HistoryPoint, Report, Session, SessionDetail, Snapshot } from "./types";

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
/** Served by `prism bridge` (end-to-end tests): the page URL carries the bridge's token. */
const bridgeToken = typeof window !== "undefined" ? new URLSearchParams(window.location.search).get("token") : null;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (inTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<T>(cmd, args);
  }
  if (bridgeToken) return bridge<T>(cmd, args);
  return mock<T>(cmd, args);
}

/** The same calls as the Tauri commands, relayed to the daemon by `prism bridge`. */
async function bridge<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const params = cmd === "act" ? args?.params : (args ?? {});
  const res = await fetch("/rpc", {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Prism-Token": bridgeToken ?? "" },
    body: JSON.stringify({ method: cmd, params }),
  });
  const body = (await res.json()) as { result?: T; error?: string };
  if (body.error !== undefined) throw new Error(body.error);
  return body.result as T;
}

export const api = {
  snapshot: () => call<Snapshot>("snapshot"),
  /** Tells the daemon a window is visible so it samples every 2 s. */
  visible: () => call<boolean>("visible"),
  history: (since: number, until?: number) => call<HistoryPoint[]>("history", { since, until }),
  act: (params: Record<string, unknown>) => call<ActionPreview>("act", { params }),
  /** Running sessions, then finished ones overlapping [since, until], newest first. */
  sessions: (since: number, until?: number) => call<Session[]>("sessions", { since, until }),
  session: (id: string) => call<SessionDetail>("session", { id }),
  /** Where CPU and memory went over [since, until]: groups, containers, commands and hints. */
  report: (since: number, until?: number) => call<Report>("report", { since, until }),
};

async function fixture<T>(path: string, empty: T): Promise<T> {
  const res = await fetch(path).catch(() => null);
  return res?.ok ? ((await res.json()) as T) : empty;
}

async function mock<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (cmd === "sessions") {
    const all = await fixture<Session[]>("/sample-sessions.json", []);
    return all.map(({ series: _series, ...s }) => s) as T;
  }
  if (cmd === "session") {
    const all = await fixture<Session[]>("/sample-sessions.json", []);
    // Fixtures may carry the detail's "usual" on the session itself.
    const session = all.find((s) => s.id === args?.id) as (Session & { usual?: unknown }) | undefined;
    const children = all.filter((s) => s.parent === args?.id);
    return { session, usual: session?.usual ?? null, children } as T;
  }
  if (cmd === "snapshot") {
    const res = await fetch("/sample-snapshot.json");
    return (await res.json()) as T;
  }
  if (cmd === "history") {
    // Optional fixture for UI work; absent in real builds.
    const res = await fetch("/sample-history.json").catch(() => null);
    return (res?.ok ? await res.json() : []) as T;
  }
  if (cmd === "report") return fixture<T>("/sample-report.json", { usage: { groups: [], containers: [], docker: null }, costs: [], hints: [] } as T);
  if (cmd === "act") return { action: "preview", preview: [] } as T;
  return true as T;
}
