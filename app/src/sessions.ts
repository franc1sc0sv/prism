// Pure helpers for session recordings (tested in __tests__/sessions.test.ts).

import type { Session } from "./types";

/** CPU time in core-seconds, said plainly: "12 core-sec", "4.2 core-min", "1.3 core-h". */
export function coreTime(cpuS: number): string {
  if (cpuS < 90) return `${Math.round(cpuS)} core-sec`;
  if (cpuS < 5400) return `${(cpuS / 60).toFixed(1)} core-min`;
  return `${(cpuS / 3600).toFixed(1)} core-h`;
}

/** "42 s", "18 min", "2.1 h", "3 d". */
export function span(seconds: number): string {
  const s = Math.max(0, seconds);
  if (s < 90) return `${Math.round(s)} s`;
  if (s < 5400) return `${Math.round(s / 60)} min`;
  if (s < 172800) return `${(s / 3600).toFixed(1)} h`;
  return `${Math.round(s / 86400)} d`;
}

export const running = (s: Session) => s.end === null;

/** Wall time from start to end (or to the last sample while running). */
export const duration = (s: Session) => (s.end ?? s.last) - s.start;

/** Share of the watched time the whole Mac's CPU was saturated (0..1). */
export const busyShare = (s: Session) => (s.observed > 0 ? Math.min(1, s.busy_s / s.observed) : 0);

/** Its share of the Mac's busy CPU while the Mac was saturated (0..1). */
export const causeShare = (s: Session) => (s.mac_busy ? Math.min(1, (s.own_busy ?? 0) / s.mac_busy) : 0);

export const avgCores = (s: Session) => (s.observed > 0 ? s.cpu_s / s.observed : 0);

/** "pnpm test · shop" */
export const title = (s: Session) => (s.project && s.kind !== "app" ? `${s.label} · ${s.project}` : s.label);

/** The most agent sessions and commands running at the same moment (nested ones not counted). */
export function mostAtOnce(sessions: Session[]): { count: number; at: number } {
  const ev: [number, number][] = [];
  for (const s of sessions) {
    if (s.kind === "app" || s.parent) continue;
    ev.push([s.start, 1], [s.end ?? s.last, -1]);
  }
  // Ends before starts at the same second: back-to-back runs do not overlap.
  ev.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  let cur = 0;
  let best = { count: 0, at: 0 };
  for (const [t, d] of ev) {
    cur += d;
    if (cur > best.count) best = { count: cur, at: t };
  }
  return best;
}

export type Filter = "all" | "agent" | "command" | "app" | "issues";

export function matches(s: Session, filter: Filter, query: string): boolean {
  if (filter === "issues" ? s.flags.length === 0 : filter !== "all" && s.kind !== filter) return false;
  const q = query.trim().toLowerCase();
  return !q || [s.label, s.project, s.host].some((x) => x?.toLowerCase().includes(q));
}

/** Most severe level among a session's flags, for the list badge. */
export function worst(s: Session): "high" | "medium" | "low" | null {
  if (s.flags.some((f) => f.level === "high")) return "high";
  if (s.flags.some((f) => f.level === "medium")) return "medium";
  return s.flags.length ? "low" : null;
}

/** Short badge text for a flag id. */
export const FLAG_SHORT: Record<string, string> = {
  slowed: "Slowed by a busy Mac",
  cause: "Saturating the Mac",
  squeeze: "Squeezing memory",
  memory: "Memory pressure",
  heavier: "Heavier than usual",
  bigger: "More memory than usual",
  slower: "Slower than usual",
  leak: "Memory growing",
  hog: "Long CPU use",
};
