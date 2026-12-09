import { describe, expect, it } from "vitest";
import { busyShare, causeShare, coreTime, matches, mostAtOnce, span, title, worst } from "../sessions";
import type { Session } from "../types";

const base: Session = {
  id: "s",
  kind: "command",
  label: "pnpm test",
  category: "devtool",
  project: "shop",
  host: "Warp",
  parent: null,
  pid: 1,
  start: 1000,
  end: 1060,
  last: 1060,
  observed: 60,
  cpu_s: 30,
  peak_cores: 2,
  avg_mem: 1,
  peak_mem: 1,
  peak_procs: 1,
  procs: 1,
  busy_s: 0,
  tight_s: 0,
  others: [],
  flags: [],
};
const s = (o: Partial<Session>): Session => ({ ...base, ...o });

describe("session words", () => {
  it("says CPU time in core units", () => {
    expect(coreTime(12.4)).toBe("12 core-sec");
    expect(coreTime(252)).toBe("4.2 core-min");
    expect(coreTime(4680)).toBe("78.0 core-min");
    expect(coreTime(7200)).toBe("2.0 core-h");
  });
  it("says durations plainly", () => {
    expect(span(42)).toBe("42 s");
    expect(span(18 * 60)).toBe("18 min");
    expect(span(2.1 * 3600)).toBe("2.1 h");
    expect(span(-5)).toBe("0 s");
  });
  it("titles commands with their project, apps without", () => {
    expect(title(base)).toBe("pnpm test · shop");
    expect(title(s({ kind: "app", label: "Docker" }))).toBe("Docker");
  });
});

describe("busy Mac share", () => {
  it("is the saturated share of the watched time, capped at 1", () => {
    expect(busyShare(s({ busy_s: 15 }))).toBe(0.25);
    expect(busyShare(s({ busy_s: 90 }))).toBe(1);
    expect(busyShare(s({ observed: 0 }))).toBe(0);
  });
});

describe("cause share", () => {
  it("is its CPU over the whole Mac's while saturated", () => {
    expect(causeShare(s({ own_busy: 120, mac_busy: 150 }))).toBe(0.8);
    expect(causeShare(s({}))).toBe(0);
  });
});

describe("most at once", () => {
  it("counts overlapping agent sessions and commands", () => {
    const list = [
      s({ id: "a", kind: "agent", start: 0, end: 100 }),
      s({ id: "b", start: 10, end: 50 }),
      s({ id: "c", start: 40, end: 60 }),
      s({ id: "d", start: 60, end: 80 }), // starts as c ends: not overlapping
    ];
    expect(mostAtOnce(list)).toEqual({ count: 3, at: 40 });
  });
  it("ignores apps and nested commands (already inside their agent)", () => {
    const list = [
      s({ id: "a", kind: "agent", start: 0, end: 100 }),
      s({ id: "n", parent: "a", start: 10, end: 20 }),
      s({ id: "x", kind: "app", start: 0, end: 100 }),
    ];
    expect(mostAtOnce(list).count).toBe(1);
  });
  it("counts running sessions up to their last sample", () => {
    const list = [s({ id: "a", end: null, start: 0, last: 100 }), s({ id: "b", start: 90, end: 95 })];
    expect(mostAtOnce(list).count).toBe(2);
  });
});

describe("filters", () => {
  const flagged = s({ flags: [{ id: "slowed", level: "high", text: "" }] });
  it("filters by kind, by issues and by text", () => {
    expect(matches(base, "command", "")).toBe(true);
    expect(matches(base, "agent", "")).toBe(false);
    expect(matches(base, "issues", "")).toBe(false);
    expect(matches(flagged, "issues", "")).toBe(true);
    expect(matches(base, "all", "SHOP")).toBe(true);
    expect(matches(base, "all", "warp")).toBe(true);
    expect(matches(base, "all", "cargo")).toBe(false);
  });
  it("ranks the worst flag", () => {
    expect(worst(base)).toBe(null);
    expect(worst(flagged)).toBe("high");
    expect(worst(s({ flags: [{ id: "hog", level: "low", text: "" }, { id: "x", level: "medium", text: "" }] }))).toBe("medium");
  });
});
