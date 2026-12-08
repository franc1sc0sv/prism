import type { Screen, Series } from "../App";
import { Bar, Spark, Status, Treemap, tint, useAction, type TreeItem } from "../components/ui";
import { cores, disk, mem, rate } from "../format";
import { describe, mergeByLabel } from "../model";
import type { Finding, Snapshot } from "../types";

const GIB = 2 ** 30;

export function Overview({
  snap,
  series,
  go,
  onChanged,
}: {
  snap: Snapshot;
  series: Series;
  go: (s: Screen, q?: string) => void;
  onChanged: () => void;
}) {
  const action = useAction(onChanged);
  const { cpu, memory: m, disk: d, net } = snap;
  const things = mergeByLabel(snap.groups);

  // Memory map: the biggest holders, then everything else as one block.
  const byMem = [...things].sort((a, b) => b.mem - a.mem);
  const shown = byMem.slice(0, 18).filter((t) => t.mem > 0);
  const rest = byMem.slice(shown.length).reduce((a, t) => a + t.mem, 0);
  const tiles: TreeItem[] = shown.map((t) => ({
    key: t.key,
    value: t.mem,
    label: t.label,
    sub: `${mem(t.mem)} · ${cores(t.cores)} cores`,
    detail: describe(t),
    category: t.category,
  }));
  if (rest > 0) tiles.push({ key: "rest", value: rest, label: "Everything else", sub: mem(rest), category: "background" });

  const byCpu = [...things].sort((a, b) => b.cores - a.cores).slice(0, 12);
  const cpuMax = Math.max(byCpu[0]?.cores ?? 0, 0.01);

  const pressure = m.pressure >= 2 ? "Critical pressure" : m.pressure === 1 ? "Under pressure" : "Pressure normal";
  const free = Math.max(0, m.total - m.used - m.cached);
  const parts = [
    { label: "Apps", v: m.app, c: "rgba(201,195,255,0.9)" },
    { label: "System", v: m.wired, c: "rgba(235,238,245,0.7)" },
    { label: "Compressed", v: m.compressed, c: "rgba(255,206,178,0.85)" },
    { label: "Cached files", v: m.cached, c: "rgba(190,196,214,0.38)" },
  ];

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
    <div className="page">
      <div className="top">
        <div className="title">Overview</div>
        <span className="sp" />
        <Status ts={snap.ts} label={`Live · ${snap.process_count} processes`} />
      </div>

      <div className="grid" style={{ gridTemplateColumns: "repeat(4, minmax(0, 1fr))", height: 104, flexShrink: 0 }}>
        <div className="pane stat">
          <div className="row1">
            <span className="lbl">CPU</span>
            <span className="meta">{cpu.cores} cores</span>
          </div>
          <div className="big">
            {cores(cpu.busy)}
            <small>busy</small>
          </div>
          <Spark className="spark" values={series.cpu} max={cpu.cores * 0.5} />
        </div>
        <div className="pane stat">
          <div className="row1">
            <span className="lbl">Memory</span>
            <span className="meta" style={m.pressure ? { color: "var(--alert)" } : undefined}>{pressure}</span>
          </div>
          <div className="big">
            {(m.used / GIB).toFixed(1)}
            <small>of {Math.round(m.total / GIB)} GB</small>
          </div>
          <Spark className="spark" values={series.mem} max={m.total} />
        </div>
        <div className="pane stat">
          <div className="row1">
            <span className="lbl">Disk</span>
            <span className="meta">{disk(d.used)} used</span>
          </div>
          <div className="big">
            {disk(d.free).split(" ")[0]}
            <small>{disk(d.free).split(" ")[1]} free</small>
          </div>
          <div style={{ marginTop: "auto", paddingBottom: 12 }}>
            <Bar frac={d.used / d.total} alert={d.free / d.total < 0.1} />
            <div className="meta" style={{ marginTop: 7 }}>
              {Math.round((d.free / d.total) * 100)}% of {disk(d.total)} left
            </div>
          </div>
        </div>
        <div className="pane stat">
          <div className="row1">
            <span className="lbl">Network</span>
            <span className="meta">↑ {rate(net.tx_rate)}</span>
          </div>
          <div className="big">
            {rate(net.rx_rate).split(" ")[0]}
            <small>{rate(net.rx_rate).split(" ")[1]} down</small>
          </div>
          <Spark className="spark" values={series.rx} />
        </div>
      </div>

      <div className="grid fill" style={{ gridTemplateColumns: "minmax(0, 1.7fr) minmax(280px, 1fr)" }}>
        <div className="pane">
          <div className="pane-h">
            <span className="pane-t">Where your memory goes</span>
            <span className="sp" />
            <span className="pane-s">
              {mem(m.used)} in use{m.swap_used > 0.25 * GIB ? ` · ${mem(m.swap_used)} swapped to disk` : ""}
            </span>
          </div>
          <div className="pane-b" style={{ paddingBottom: 0 }}>
            <div className="memseg">
              {parts.map((p) => (
                <i key={p.label} style={{ width: `${(p.v / m.total) * 100}%`, background: p.c }} />
              ))}
            </div>
            <div className="legend">
              {parts.map((p) => (
                <span key={p.label}>
                  <i style={{ background: p.c }} />
                  {p.label} <b>{mem(p.v)}</b>
                </span>
              ))}
              <span>
                <i style={{ background: "rgba(255,255,255,0.1)" }} />
                Free <b>{mem(free)}</b>
              </span>
            </div>
          </div>
          <Treemap items={tiles} onPick={(t) => t.key !== "rest" && go("processes", t.label)} />
        </div>

        <div style={{ display: "flex", flexDirection: "column", gap: 10, minHeight: 0 }}>
          <div className="pane fill">
            <div className="pane-h">
              <span className="pane-t">Using CPU now</span>
              <span className="sp" />
              <span className="pane-s">cores</span>
            </div>
            <div className="scroll" style={{ paddingBottom: 8 }}>
              {byCpu.map((t) => (
                <div key={t.key} className="mini tr click" onClick={() => go("processes", t.label)} style={{ minHeight: 0 }}>
                  <div className="cell">
                    <span className="dot" style={{ background: tint(t.category, 0.9) }} />
                    <div style={{ minWidth: 0 }}>
                      <div className="ellipsis strong">{t.label}</div>
                      <div className="meta ellipsis">{describe(t)}</div>
                    </div>
                  </div>
                  <Bar frac={t.cores / cpuMax} />
                  <span className="num strong">{cores(t.cores)}</span>
                </div>
              ))}
            </div>
          </div>

          <div className="pane fill">
            <div className="pane-h">
              <span className="pane-t">Needs attention</span>
              <span className="sp" />
              <span className="pane-s">{snap.findings.length || "All clear"}</span>
            </div>
            {snap.findings.length === 0 ? (
              <div className="empty">Nothing stands out. Your Mac looks healthy.</div>
            ) : (
              <div className="scroll" style={{ paddingBottom: 6 }}>
                {snap.findings.map((f) => {
                  const [n, ...unit] = f.value.split(" ");
                  const clean = f.action?.startsWith("clean:");
                  return (
                    <div key={f.id} className="find">
                      <span className="n" style={f.level === "high" ? { color: "var(--alert)" } : undefined}>
                        {n}
                        {unit.length ? <small>{unit.join(" ")}</small> : null}
                      </span>
                      <span className="x">{f.text}</span>
                      {f.action ? (
                        <button className={`btn sm${clean ? "" : " glass"}`} onClick={() => onFinding(f)}>
                          {clean ? "Clean up" : "Show"}
                        </button>
                      ) : (
                        <span />
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      </div>
      {action.element}
    </div>
  );
}
