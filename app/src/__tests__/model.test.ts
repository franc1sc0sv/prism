import { describe, expect, it } from "vitest";
import { squarify } from "../components/ui";
import { ago, cores, disk, mem, rate } from "../format";
import { describe as describeThing, isLeftover, mergeByLabel } from "../model";
import { bySource, ranges } from "../screens/Ports";
import type { Group, PortRow } from "../types";

const GiB = 2 ** 30;

function group(p: Partial<Group> & Pick<Group, "label" | "category">): Group {
  return { cores: 0, mem: 0, count: 1, ports: [], projects: [], agents: [], orphans: 0, procs: [], ...p };
}

describe("units", () => {
  it("shows memory in binary units like Activity Monitor", () => {
    expect(mem(24 * GiB)).toBe("24 GB");
    expect(mem(1.5 * GiB)).toBe("1.5 GB");
    expect(mem(300 * 2 ** 20)).toBe("300 MB");
  });
  it("shows disk in decimal units like Finder", () => {
    expect(disk(995e9)).toBe("995 GB");
    expect(disk(2.5e12)).toBe("2.5 TB");
    expect(disk(4.2e9)).toBe("4.2 GB");
  });
  it("shows CPU as cores, never as percentages above 100", () => {
    expect(cores(5.04)).toBe("5.0");
    expect(cores(0.257)).toBe("0.26");
    expect(cores(12.34)).toBe("12.3");
    expect(cores(7.7)).not.toContain("%");
  });
  it("formats rates and ages", () => {
    expect(rate(29_000)).toBe("29 KB/s");
    expect(rate(12_500_000)).toBe("13 MB/s");
    const now = 1_000_000;
    expect(ago(now - 30, now)).toBe("30 s");
    expect(ago(now - 600, now)).toBe("10 min");
    expect(ago(now - 26 * 3600, now)).toBe("26 h");
    expect(ago(now - 5 * 86400, now)).toBe("5 d");
  });
});

describe("mergeByLabel", () => {
  it("shows one Docker, not the app and its VM separately", () => {
    const merged = mergeByLabel([
      group({ label: "Docker", category: "vm", cores: 2, mem: 16 * GiB, count: 1 }),
      group({ label: "Docker", category: "app", cores: 0.2, mem: 1 * GiB, count: 11, ports: [80] }),
      group({ label: "Spotify", category: "app", mem: 2 * GiB, count: 9 }),
    ]);
    expect(merged).toHaveLength(2);
    const docker = merged.find((t) => t.label === "Docker")!;
    expect(docker.category).toBe("vm"); // the heavier side names it
    expect(docker.mem).toBe(17 * GiB);
    expect(docker.cores).toBeCloseTo(2.2);
    expect(docker.count).toBe(12);
    expect(docker.groups).toHaveLength(2);
  });
  it("does not mutate the input groups", () => {
    const g = group({ label: "A", category: "app", ports: [1], procs: [] });
    mergeByLabel([g, group({ label: "A", category: "app", ports: [2] })]);
    expect(g.ports).toEqual([1]);
  });
  it("describes a thing by kind and project", () => {
    expect(describeThing({ category: "devtool", projects: ["shop", "api", "web"], count: 3 })).toBe("Dev tools · shop, api");
    expect(describeThing({ category: "app", projects: [], count: 1 })).toBe("Apps");
  });
});

describe("isLeftover", () => {
  const c = (name: string, compose: string | null = null, labels: Record<string, string> = {}) => ({ name, compose_project: compose, labels });
  it("flags throwaway and test containers only", () => {
    expect(isLeftover(c("flamboyant_fermat"))).toBe(true);
    expect(isLeftover(c("pg", null, { "org.testcontainers": "true" }))).toBe(true);
    expect(isLeftover(c("flamboyant_fermat", "shop"))).toBe(false);
    expect(isLeftover(c("shop-db-1"))).toBe(false);
    expect(isLeftover(c("my_db_2"))).toBe(false);
  });
});

describe("memory map layout", () => {
  const values = [17, 2.4, 2.3, 2.1, 1.8, 1.7, 1.6, 1.5, 1.4, 1.3, 1, 0.9, 0.5, 0.2];
  const W = 1.6;
  const H = 1;
  const rects = squarify(values, 0, 0, W, H);
  const total = values.reduce((a, b) => a + b, 0);

  it("gives every block an area proportional to its value", () => {
    rects.forEach((r, i) => expect(r.w * r.h).toBeCloseTo((values[i] / total) * W * H, 6));
  });
  it("fills the box exactly, with nothing outside it", () => {
    const area = rects.reduce((a, r) => a + r.w * r.h, 0);
    expect(area).toBeCloseTo(W * H, 6);
    for (const r of rects) {
      expect(r.x).toBeGreaterThanOrEqual(-1e-9);
      expect(r.y).toBeGreaterThanOrEqual(-1e-9);
      expect(r.x + r.w).toBeLessThanOrEqual(W + 1e-9);
      expect(r.y + r.h).toBeLessThanOrEqual(H + 1e-9);
    }
  });
  it("never overlaps blocks", () => {
    for (let i = 0; i < rects.length; i++)
      for (let j = i + 1; j < rects.length; j++) {
        const a = rects[i];
        const b = rects[j];
        const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
        const oy = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
        expect(ox > 1e-9 && oy > 1e-9).toBe(false);
      }
  });
  it("handles nothing to show", () => {
    expect(squarify([], 0, 0, 1, 1)).toEqual([]);
    expect(squarify([0, 0], 0, 0, 1, 1)).toEqual([]);
  });
});

describe("ports", () => {
  const row = (port: number, pid: number, extra: Partial<PortRow> = {}): PortRow => ({
    port, pid, addrs: ["127.0.0.1"], public: false, process: "node", path: "/x/node", category: "devtool",
    label: "Dev servers", project: null, agent: null, container: null, image: null, started: 0, cores: 0, mem: 1, ...extra,
  });
  it("collapses consecutive ports into ranges", () => {
    expect(ranges([3000, 3001, 3002, 5432, 8080, 8081])).toBe(":3000–3002  :5432  :8080–8081");
    expect(ranges([22])).toBe(":22");
  });
  it("shows one row per process, and one per container behind Docker", () => {
    const s = bySource([
      row(3001, 7), row(3000, 7), row(5432, 9, { public: true, addrs: ["0.0.0.0"] }),
      row(1025, 50, { container: "maildev", category: "app" }), row(1080, 50, { container: "maildev", category: "app" }),
      row(6379, 50, { container: "redis", category: "app" }),
    ]);
    expect(s).toHaveLength(4);
    expect(s.find((x) => x.pid === 7)!.ports).toEqual([3000, 3001]);
    expect(s.find((x) => x.container === "maildev")!.ports).toEqual([1025, 1080]);
    expect(s.find((x) => x.pid === 9)!.public).toBe(true);
  });
});
