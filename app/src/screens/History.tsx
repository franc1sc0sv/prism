import { useEffect, useState } from "react";
import { api } from "../api";
import { Bar, Chart, Seg, tint } from "../components/ui";
import { CATEGORY_TITLES, cores, mem, rate } from "../format";
import type { HistoryPoint, Snapshot } from "../types";

type Range = "1h" | "24h" | "7d" | "90d";
type Metric = "cpu" | "mem" | "swap" | "rx";

const RANGES: { id: Range; label: string; secs: number; words: string }[] = [
  { id: "1h", label: "1 h", secs: 3600, words: "the last hour" },
  { id: "24h", label: "24 h", secs: 86400, words: "the last day" },
  { id: "7d", label: "7 d", secs: 7 * 86400, words: "the last week" },
  { id: "90d", label: "90 d", secs: 90 * 86400, words: "the last 90 days" },
];

const METRICS: { id: Metric; label: string; fmt: (v: number) => string }[] = [
  { id: "cpu", label: "CPU", fmt: (v) => `${cores(v)}` },
  { id: "mem", label: "Memory", fmt: (v) => mem(v) },
  { id: "swap", label: "Swap", fmt: (v) => mem(v) },
  { id: "rx", label: "Network", fmt: (v) => rate(v) },
];

export function History({ snap }: { snap: Snapshot }) {
  const [range, setRange] = useState<Range>("1h");
  const [metric, setMetric] = useState<Metric>("mem");
  const [points, setPoints] = useState<HistoryPoint[]>([]);
  const r = RANGES.find((x) => x.id === range)!;
  const mt = METRICS.find((x) => x.id === metric)!;

  useEffect(() => {
    let live = true;
    const load = () =>
      api
        .history(Math.floor(Date.now() / 1000) - r.secs)
        .then((p) => live && setPoints(p))
        .catch(() => {});
    load();
    const t = window.setInterval(load, 15000);
    return () => {
      live = false;
      window.clearInterval(t);
    };
  }, [r.secs]);

  const series = points.map((p) => ({ t: p.t, v: p[metric] }));
  const avg = series.reduce((a, p) => a + p.v, 0) / Math.max(series.length, 1);
  const peak = series.reduce((a, p) => (p.v > a.v ? p : a), series[0] ?? { t: 0, v: 0 });
  const max = metric === "cpu" ? snap.cpu.cores * 0.5 : metric === "mem" ? snap.memory.total : undefined;

  // Average share per group over the range, for whichever of CPU or memory fits the metric.
  const byMem = metric !== "cpu";
  const totals = new Map<string, { cat: string; v: number }>();
  for (const p of points)
    for (const [cat, label, c, m] of p.g) {
      const e = totals.get(label) ?? { cat, v: 0 };
      e.v += byMem ? m : c;
      totals.set(label, e);
    }
  const n = Math.max(points.length, 1);
  const top = [...totals.entries()].map(([label, e]) => ({ label, cat: e.cat, v: e.v / n })).sort((a, b) => b.v - a.v).slice(0, 14);
  const topMax = Math.max(top[0]?.v ?? 0, 1e-9);

  return (
    <div className="page">
      <div className="top">
        <div className="title">History</div>
        <span className="sp" />
        <Seg value={range} onChange={setRange} options={RANGES.map((x) => ({ id: x.id, label: x.label }))} />
      </div>

      <div className="grid fill" style={{ gridTemplateColumns: "minmax(0, 1.9fr) minmax(250px, 1fr)" }}>
        <div className="pane">
          <div className="pane-h">
            <Seg value={metric} onChange={setMetric} options={METRICS.map((x) => ({ id: x.id, label: x.label }))} />
            <span className="sp" />
            <span className="pane-s">{points.length} samples</span>
          </div>
          <div className="strip" style={{ padding: "4px 0 12px" }}>
            <div>
              <div className="big">{mt.fmt(series[series.length - 1]?.v ?? 0)}</div>
              <div className="meta">now</div>
            </div>
            <div>
              <div className="big">{mt.fmt(avg)}</div>
              <div className="meta">average</div>
            </div>
            <div>
              <div className="big">{mt.fmt(peak.v)}</div>
              <div className="meta">peak{peak.t ? ` · ${when(peak.t)}` : ""}</div>
            </div>
          </div>
          <Chart points={series} max={max} format={mt.fmt} />
          <div style={{ height: 10 }} />
        </div>

        <div className="pane">
          <div className="pane-h">
            <span className="pane-t">Biggest users</span>
            <span className="sp" />
            <span className="pane-s">{byMem ? "avg memory" : "avg cores"}</span>
          </div>
          {top.length === 0 ? (
            <div className="empty">Builds up while Prism runs.</div>
          ) : (
            <div className="scroll" style={{ paddingBottom: 8 }}>
              {top.map((u) => (
                <div key={u.label} className="mini">
                  <div className="cell">
                    <span className="dot" style={{ background: tint(u.cat, 0.9) }} />
                    <div style={{ minWidth: 0 }}>
                      <div className="ellipsis strong">{u.label}</div>
                      <div className="meta">{CATEGORY_TITLES[u.cat] ?? u.cat}</div>
                    </div>
                  </div>
                  <Bar frac={u.v / topMax} />
                  <span className="num strong">{byMem ? mem(u.v) : cores(u.v)}</span>
                </div>
              ))}
              <div className="meta" style={{ padding: "8px 16px" }}>Over {r.words}.</div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

function when(t: number): string {
  const d = new Date(t * 1000);
  const today = new Date().toDateString() === d.toDateString();
  return today
    ? d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
    : d.toLocaleDateString([], { weekday: "short", hour: "2-digit", minute: "2-digit" });
}
