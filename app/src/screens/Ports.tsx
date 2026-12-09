import { useState } from "react";
import type { Screen } from "../App";
import { Bar, Kind, Load, Search, Seg, SortHead, Status, sortBy, useAction, useSort } from "../components/ui";
import { CATEGORY_TITLES, ago, mem } from "../format";
import type { PortRow, Snapshot } from "../types";

type Reach = "all" | "network" | "local";
const COLS = "118px minmax(0, 1fr) minmax(0, 0.6fr) 92px 48px 52px 72px 64px";

/** Docker and VM processes publish ports for containers; stopping them would stop Docker itself. */
const isRuntime = (r: PortRow) => r.category === "vm" || r.container !== null;

/** One source (a process, or a container behind Docker) and every port it holds. */
interface Source extends PortRow {
  ports: number[];
}

export function bySource(rows: PortRow[]): Source[] {
  const m = new Map<string, Source>();
  for (const r of rows) {
    const key = r.container ? `c:${r.container}` : `p:${r.pid}`;
    const s = m.get(key);
    if (s) {
      s.ports.push(r.port);
      s.public ||= r.public;
      for (const a of r.addrs) if (!s.addrs.includes(a)) s.addrs.push(a);
    } else m.set(key, { ...r, addrs: [...r.addrs], ports: [r.port] });
  }
  return [...m.values()].map((s) => ({ ...s, ports: s.ports.sort((a, b) => a - b) }));
}

/** [3000, 3001, 3002, 5432] → ":3000–3002  :5432" */
export function ranges(ports: number[]): string {
  const out: string[] = [];
  for (let i = 0; i < ports.length; ) {
    let j = i;
    while (j + 1 < ports.length && ports[j + 1] === ports[j] + 1) j++;
    out.push(j > i ? `:${ports[i]}–${ports[j]}` : `:${ports[i]}`);
    i = j + 1;
  }
  return out.join("  ");
}

export function Ports({ snap, go, onChanged }: { snap: Snapshot; go: (s: Screen, q?: string) => void; onChanged: () => void }) {
  const [reach, setReach] = useState<Reach>("all");
  const [query, setQuery] = useState("");
  const [sort, by] = useSort<"port" | "source" | "by" | "reach" | "up" | "cores" | "mem">("mem");
  const action = useAction(onChanged);
  const rows = snap.ports ?? [];

  const q = query.trim().toLowerCase();
  const matching = bySource(rows).filter(
    (r) =>
      (reach === "all" || (reach === "network") === r.public) &&
      (!q ||
        r.ports.some((p) => String(p).includes(q)) ||
        [r.process, r.label, r.project, r.agent, r.container, r.image].some((x) => x?.toLowerCase().includes(q))),
  );
  const shown = sortBy(matching, sort, {
    port: (r) => r.ports[0] ?? 0,
    source: (r) => (r.container ?? r.label).toLowerCase(),
    by: (r) => (r.agent ?? r.project ?? "~").toLowerCase(),
    reach: (r) => Number(r.public),
    up: (r) => (r.started ? -r.started : -Infinity),
    cores: (r) => r.cores,
    mem: (r) => r.mem,
  });
  const maxMem = Math.max(...shown.map((r) => r.mem), 1);
  const open = rows.filter((r) => r.public);
  const owners = new Set(rows.map((r) => r.pid));
  const fromAgents = rows.filter((r) => r.agent).length;
  const fromDocker = rows.filter((r) => r.container).length;

  return (
    <div className="page">
      <div className="top">
        <div className="title">Ports</div>
        <span className="sp" />
        <Search value={query} onChange={setQuery} placeholder="Port, app, project, container" />
        <Seg
          value={reach}
          onChange={setReach}
          options={[
            { id: "all", label: "All" },
            { id: "network", label: "Open to network" },
            { id: "local", label: "This Mac only" },
          ]}
        />
      </div>

      <div className="pane strip">
        <div>
          <div className="big">{rows.length}</div>
          <div className="meta">listening</div>
        </div>
        <div>
          <div className="big" style={open.length ? { color: "var(--alert)" } : undefined}>{open.length}</div>
          <div className="meta">open to the network</div>
        </div>
        <div>
          <div className="big">{owners.size}</div>
          <div className="meta">processes behind them</div>
        </div>
        <div>
          <div className="big">{fromAgents}</div>
          <div className="meta">opened by AI sessions</div>
        </div>
        <div>
          <div className="big">{fromDocker}</div>
          <div className="meta">published by containers</div>
        </div>
      </div>

      <div className="pane fill">
        {rows.length === 0 ? (
          <div className="empty">
            <div>
              <div className="strong">Nothing is listening</div>
              Servers, databases and dev tools show up here as soon as they open a port.
            </div>
          </div>
        ) : (
          <div className="tbl" style={{ ["--cols" as string]: COLS }}>
            <div className="th">
              <SortHead k="port" s={sort} by={by}>Ports</SortHead>
              <SortHead k="source" s={sort} by={by}>Source</SortHead>
              <SortHead k="by" s={sort} by={by}>Started by</SortHead>
              <SortHead k="reach" s={sort} by={by}>Reach</SortHead>
              <SortHead k="up" s={sort} by={by} num>Up</SortHead>
              <SortHead k="cores" s={sort} by={by} num>CPU</SortHead>
              <SortHead k="mem" s={sort} by={by} num>Memory</SortHead>
              <span />
            </div>
            <div className="scroll">
              {shown.length === 0 ? (
                <div className="empty">Nothing matches.</div>
              ) : (
                shown.map((r) => (
                  <div key={`${r.container ?? r.pid}`} className="tr click" onClick={() => go("processes", r.label)}>
                    <div style={{ minWidth: 0 }} title={r.ports.map((p) => `:${p}`).join(" ")}>
                      <div className="mono strong ellipsis" style={{ fontSize: 12 }}>{ranges(r.ports)}</div>
                      {r.ports.length > 1 ? <div className="meta">{r.ports.length} ports</div> : null}
                    </div>
                    <div className="cell">
                      <Kind category={r.category} />
                      <div style={{ minWidth: 0 }}>
                        <div className="ellipsis">
                          <span className="t">{r.container ?? r.label}</span>
                        </div>
                        <div className="meta ellipsis" title={r.path}>
                          {r.container ? `${r.image ?? "container"} · via ${r.label}` : `${r.process} · pid ${r.pid} · ${CATEGORY_TITLES[r.category]}`}
                        </div>
                      </div>
                    </div>
                    <span className="meta ellipsis">{r.agent ?? r.project ?? "—"}</span>
                    <div className="cell" style={{ gap: 7 }} title={r.addrs.join(", ")}>
                      <span className={`dot${r.public ? " alert" : ""}`} />
                      <span className="meta">{r.public ? "Network" : "This Mac"}</span>
                    </div>
                    <span className="num meta">{r.started ? ago(r.started) : "—"}</span>
                    <Load c={r.cores} />
                    <div className="val">
                      <span className="num">{mem(r.mem)}</span>
                      <Bar frac={r.mem / maxMem} />
                    </div>
                    <div className="act" onClick={(e) => e.stopPropagation()}>
                      {isRuntime(r) ? null : (
                        <button className="btn glass sm" onClick={() => action.ask(`Stop ${r.process} (${ranges(r.ports)})`, { action: "kill", pid: r.pid })}>
                          Stop
                        </button>
                      )}
                    </div>
                  </div>
                ))
              )}
            </div>
            <div className="th" style={{ boxShadow: "inset 0 0.5px 0 var(--hair-2)" }}>
              <span>{shown.length} sources</span>
              <span className="meta ellipsis">CPU and memory are per process</span>
              <span />
              <span />
              <span />
              <span />
              <span />
              <Status ts={snap.ts} label="Live" />
            </div>
          </div>
        )}
      </div>
      {action.element}
    </div>
  );
}
