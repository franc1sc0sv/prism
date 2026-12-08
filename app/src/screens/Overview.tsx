import { useState } from "react";
import type { Screen } from "../App";
import { Live, Track, useAction } from "../components/ui";
import { cores, disk, mem, rate } from "../format";
import type { Finding, Snapshot } from "../types";

type By = "cores" | "mem";

export function Overview({ snap, go, onChanged }: { snap: Snapshot; go: (s: Screen) => void; onChanged: () => void }) {
  const [by, setBy] = useState<By>("cores");
  const action = useAction(onChanged);
  const { cpu, memory: m, disk: d } = snap;

  // Merge groups that are the same thing seen from two sides (an app and the VM it runs).
  const merged = new Map<string, { label: string; cores: number; mem: number }>();
  for (const g of snap.groups) {
    if (g.category === "system" && by === "cores") continue;
    const m = merged.get(g.label) ?? { label: g.label, cores: 0, mem: 0 };
    m.cores += g.cores;
    m.mem += g.mem;
    merged.set(g.label, m);
  }
  const top = [...merged.values()].sort((a, b) => (by === "cores" ? b.cores - a.cores : b.mem - a.mem)).slice(0, 6);
  const topMax = Math.max(...top.map((g) => (by === "cores" ? g.cores : g.mem)), 0.0001);

  function onFinding(f: Finding) {
    const a = f.action ?? "";
    if (a.startsWith("clean:")) {
      const what = a.slice(6);
      action.ask(what === "orphans" ? "Stop orphaned processes" : "Remove leftover containers", { action: what });
    } else if (a.startsWith("open:")) {
      const target = a.slice(5).split("?")[0];
      go(target === "disk" ? "overview" : (target as Screen));
    }
  }

  return (
    <>
      <div className="head">
        <div className="h1">Overview</div>
        <Live ts={snap.ts} label={`Live · ${snap.process_count} processes`} />
      </div>

      <div className="g gp" style={{ display: "grid", gridTemplateColumns: "1fr 1px 1fr 1px 1fr", gap: 22, padding: 20 }}>
        <div>
          <div className="lb">CPU</div>
          <div className="num" style={{ margin: "8px 0 12px" }}>
            {cores(cpu.busy)}
            <small>/ {cpu.cores} cores</small>
          </div>
          <Track frac={cpu.busy / cpu.cores} hot={cpu.busy / cpu.cores > 0.7} />
          <div className="m" style={{ marginTop: 8 }}>
            {Math.round((cpu.busy / cpu.cores) * 100)}% of the machine
          </div>
        </div>
        <div className="divider" />
        <div>
          <div className="lb">Memory</div>
          <div className="num" style={{ margin: "8px 0 12px" }}>
            {(m.used / 2 ** 30).toFixed(1)}
            <small>/ {Math.round(m.total / 2 ** 30)} GB</small>
          </div>
          <Track frac={m.used / m.total} hot={m.pressure > 0} />
          <div className="m" style={{ marginTop: 8 }}>
            {m.swap_used > 2 ** 30 ? `+ ${mem(m.swap_used)} swap` : m.pressure > 0 ? "Under pressure" : "Pressure normal"}
          </div>
        </div>
        <div className="divider" />
        <div>
          <div className="lb">Disk</div>
          <div className="num" style={{ margin: "8px 0 12px" }}>
            {Math.round(d.used / 1e9)}
            <small>/ {disk(d.total)}</small>
          </div>
          <Track frac={d.used / d.total} hot={d.free / d.total < 0.1} />
          <div className="m" style={{ marginTop: 8 }}>
            {disk(d.free)} free · ↓ {rate(snap.net.rx_rate)}
          </div>
        </div>
      </div>

      <div className="grid2" style={{ marginTop: 12 }}>
        <div className="g">
          <div className="row" style={{ marginBottom: 14 }}>
            <div className="tb">Where it goes</div>
            <span className="sp" />
            <div className="chips">
              <button className={`chip${by === "cores" ? " on" : ""}`} onClick={() => setBy("cores")}>Cores</button>
              <button className={`chip${by === "mem" ? " on" : ""}`} onClick={() => setBy("mem")}>Memory</button>
            </div>
          </div>
          <div className="stack" style={{ gap: 13 }}>
            {top.map((g, i) => {
              const val = by === "cores" ? g.cores : g.mem;
              return (
                <div key={g.label}>
                  <div className="row" style={{ marginBottom: 6 }}>
                    <span className="t ellipsis">{g.label}</span>
                    <span className="sp" />
                    <span className="v">{by === "cores" ? cores(g.cores) : mem(g.mem)}</span>
                  </div>
                  <Track frac={val / topMax} hot={i === 0 && by === "cores" && g.cores > cpu.cores * 0.25} />
                </div>
              );
            })}
          </div>
        </div>

        <div className="g" style={{ display: "flex", flexDirection: "column" }}>
          <div className="tb" style={{ marginBottom: 6 }}>Needs attention</div>
          {snap.findings.length === 0 ? (
            <div className="empty">Nothing stands out. Your Mac looks healthy.</div>
          ) : (
            <div className="list" style={{ flex: 1 }}>
              {snap.findings.slice(0, 5).map((f) => (
                <div key={f.id} className="row clickable" onClick={() => onFinding(f)} style={{ padding: "10px 4px" }}>
                  <FindingValue value={f.value} />
                  <span className="m" style={{ color: "rgba(255,255,255,.78)" }}>{f.text}</span>
                  {f.level === "high" ? <span className="dot" style={{ background: "var(--alert)", boxShadow: "0 0 8px var(--alert)" }} /> : null}
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

      <div className="row m" style={{ marginTop: 14, justifyContent: "center", fontSize: 11 }}>
        Prism uses {snap.own.cores.toFixed(3)} cores · {mem(snap.own.mem)} · {snap.own.tick_ms.toFixed(0)} ms per sample
      </div>
      {action.element}
    </>
  );
}

/** "19 GB" → big "19" + small "GB", so every value lines up. */
function FindingValue({ value }: { value: string }) {
  const [n, ...unit] = value.split(" ");
  return (
    <span className="num" style={{ fontSize: 20, minWidth: 64, whiteSpace: "nowrap" }}>
      {n}
      {unit.length ? <small style={{ fontSize: 11 }}>{unit.join(" ")}</small> : null}
    </span>
  );
}
