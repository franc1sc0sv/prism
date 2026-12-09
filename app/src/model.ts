// View-model helpers shared by screens.

import { CATEGORY_TITLES } from "./format";
import type { Category, Container, Group, ProcRow, Snapshot } from "./types";

/** One thing on the Mac, even when it shows up as several groups (Docker the app and Docker the VM). */
export interface Thing {
  key: string;
  label: string;
  category: Category;
  cores: number;
  mem: number;
  count: number;
  orphans: number;
  ports: number[];
  projects: string[];
  procs: ProcRow[];
  groups: Group[];
}

export function mergeByLabel(groups: Group[]): Thing[] {
  const m = new Map<string, Thing>();
  for (const g of groups) {
    const t = m.get(g.label);
    if (!t) {
      m.set(g.label, {
        key: g.label,
        label: g.label,
        category: g.category,
        cores: g.cores,
        mem: g.mem,
        count: g.count,
        orphans: g.orphans,
        ports: [...g.ports],
        projects: [...g.projects],
        procs: [...g.procs],
        groups: [g],
      });
      continue;
    }
    // The heavier side names the kind (Docker's VM outweighs its menu bar app).
    if (g.mem > Math.max(...t.groups.map((x) => x.mem))) t.category = g.category;
    t.cores += g.cores;
    t.mem += g.mem;
    t.count += g.count;
    t.orphans += g.orphans;
    t.ports.push(...g.ports);
    for (const p of g.projects) if (!t.projects.includes(p)) t.projects.push(p);
    t.procs.push(...g.procs);
    t.groups.push(g);
  }
  return [...m.values()];
}

/** "Dev tools · my-app": the kind, plus the project when there is one. */
export function describe(t: Pick<Thing, "category" | "projects" | "count">): string {
  const parts = [CATEGORY_TITLES[t.category] ?? t.category];
  if (t.projects.length) parts.push(t.projects.slice(0, 2).join(", "));
  return parts.join(" · ");
}

/** Same rule as the core: made by a test tool, or Docker's random name with no Compose project. */
export function isLeftover(c: Pick<Container, "name" | "labels" | "compose_project">): boolean {
  if (Object.keys(c.labels).some((k) => k.startsWith("org.testcontainers"))) return true;
  const parts = c.name.split("_");
  return !c.compose_project && parts.length === 2 && parts.every((p) => /^[a-z]+$/.test(p));
}

/**
 * For the container engine's VM: how much of what it claimed is in RAM right now.
 * Its claim (Activity Monitor's number) includes memory macOS has compressed or swapped.
 */
export function vmInRam(t: Pick<Thing, "category" | "mem">, docker: Snapshot["docker"]): number | null {
  if (t.category !== "vm" || !docker.vm_resident || !docker.vm_mem) return null;
  return Math.abs(t.mem - docker.vm_mem) <= docker.vm_mem * 0.05 ? docker.vm_resident : null;
}
