import { useEffect, useState } from "react";
import { api } from "../api";
import { Live, Sparkline } from "../components/ui";
import { cores, mem } from "../format";
import type { HistoryPoint, Snapshot } from "../types";

const RANGES = [
  { id: "1h", label: "1 hour", secs: 3600 },
  { id: "24h", label: "24 hours", secs: 86400 },
  { id: "7d", label: "7 days", secs: 7 * 86400 },
  { id: "90d", label: "90 days", secs: 90 * 86400 },
];

export function History({ snap }: { snap: Snapshot }) {
  const [range, setRange] = useState(RANGES[0]);
  const [points, setPoints] = useState<HistoryPoint[]>([]);

  useEffect(() => {
    let live = true;
    const load = () =>
      api
        .history(Math.floor(Date.now() / 1000) - range.secs)
        .then((p) => live && setPoints(p))
        .catch(() => {});
    load();
    const t = window.setInterval(load, 15000);
    return () => {
      live = false;
      window.clearInterval(t);
    };
  }, [range]);

  const peakCpu = points.reduce((a, p) => (p.cpu > a.cpu ? p : a), points[0] ?? null);
  const peakMem = points.reduce((a, p) => (p.mem > a.mem ? p : a), points[0] ?? null);

  // Who used the most on average over the range.
  const totals = new Map<string, number>();
  for (const p of points) for (const [, label, c] of p.g) totals.set(label, (totals.get(label) ?? 0) + c);
  const topUsers = [...totals.entries()].sort((a, b) => b[1] - a[1]).slice(0, 6);
  const n = Math.max(points.length, 1);

  return (
    <>
      <div className="head">
        <div className="h1">History</div>
        <Live ts={snap.ts} label={`${points.length} samples`} />
      </div>
      <div className="chips" style={{ marginBottom: 14 }}>
        {RANGES.map((r) => (
          <button key={r.id} className={`chip${range.id === r.id ? " on" : ""}`} onClick={() => setRange(r)}>
            {r.label}
          </button>
        ))}
      </div>

      <div className="grid2" style={{ gridTemplateColumns: "1fr 1fr" }}>
        <div className="g">
          <div className="row" style={{ marginBottom: 10 }}>
            <div className="tb">CPU</div>
            <span className="sp" />
            {peakCpu ? <span className="m">peak {cores(peakCpu.cpu)} cores · {when(peakCpu.t)}</span> : null}
          </div>
          <Sparkline values={points.map((p) => p.cpu)} max={snap.cpu.cores} height={90} />
        </div>
        <div className="g">
          <div className="row" style={{ marginBottom: 10 }}>
            <div className="tb">Memory</div>
            <span className="sp" />
            {peakMem ? <span className="m">peak {mem(peakMem.mem)} · {when(peakMem.t)}</span> : null}
          </div>
          <Sparkline values={points.map((p) => p.mem)} max={snap.memory.total} height={90} />
        </div>
      </div>

      <div className="g" style={{ marginTop: 12 }}>
        <div className="tb" style={{ marginBottom: 8 }}>Biggest users over {range.label}</div>
        {topUsers.length === 0 ? (
          <div className="empty">History builds up while the daemon runs.</div>
        ) : (
          <div className="list">
            {topUsers.map(([label, total]) => (
              <div key={label} className="row">
                <span className="t">{label}</span>
                <span className="sp" />
                <span className="v">{cores(total / n)}</span>
                <span className="m">cores on average</span>
              </div>
            ))}
          </div>
        )}
      </div>
    </>
  );
}

function when(t: number): string {
  const d = new Date(t * 1000);
  const today = new Date().toDateString() === d.toDateString();
  return today ? d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : d.toLocaleDateString([], { weekday: "short", hour: "2-digit", minute: "2-digit" });
}
