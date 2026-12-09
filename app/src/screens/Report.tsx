import { useEffect, useState } from "react";
import { api } from "../api";
import { Bar, Kind, Seg, SortHead, sortBy, tint, useAction, useSort } from "../components/ui";
import { CATEGORY_TITLES, cores, mem } from "../format";
import type { ContainerUsage, Cost, GroupUsage, Report as Data } from "../types";

type Range = "24h" | "7d" | "30d";
type Tab = "groups" | "commands" | "containers";

const RANGES: { id: Range; label: string; secs: number }[] = [
  { id: "24h", label: "24 h", secs: 86400 },
  { id: "7d", label: "7 d", secs: 7 * 86400 },
  { id: "30d", label: "30 d", secs: 30 * 86400 },
];

const TABS: { id: Tab; label: string }[] = [
  { id: "groups", label: "Apps and groups" },
  { id: "commands", label: "Commands" },
  { id: "containers", label: "Containers" },
];

/** Where CPU and memory went over a window, and what is worth fixing. */
export function Report({ onChanged }: { onChanged: () => void }) {
  const [range, setRange] = useState<Range>("24h");
  const [tab, setTab] = useState<Tab>("groups");
  const [data, setData] = useState<Data | null>(null);
  const [error, setError] = useState<string | null>(null);
  const action = useAction(onChanged);
  const r = RANGES.find((x) => x.id === range)!;

  useEffect(() => {
    let live = true;
    const load = () =>
      api
        .report(Math.floor(Date.now() / 1000) - r.secs)
        .then((d) => live && (setData(d), setError(null)))
        .catch((e) => live && setError(String(e)));
    load();
    const t = window.setInterval(load, 60000);
    return () => {
      live = false;
      window.clearInterval(t);
    };
  }, [r.secs]);

  const u = data?.usage;
  return (
    <div className="page">
      <div className="top">
        <div className="title">Report</div>
        <span className="sp" />
        <Seg value={range} onChange={setRange} options={RANGES.map((x) => ({ id: x.id, label: x.label }))} />
      </div>

      {error ? <div className="empty">{error}</div> : null}
      {!u ? (
        <div className="empty">Reading the history…</div>
      ) : u.points === 0 ? (
        <div className="empty">Builds up while Prism runs.</div>
      ) : (
        <>
          <div className="pane" style={{ flexShrink: 0 }}>
            <div className="strip">
              <div>
                <div className="big">{cores(u.avg_cpu)}</div>
                <div className="meta">cores on average · {cores(u.peak_cpu)} peak</div>
              </div>
              <div>
                <div className="big" style={u.saturated_hours >= 0.1 ? { color: "var(--alert)" } : undefined}>{hours(u.saturated_hours)}</div>
                <div className="meta">CPU saturated</div>
              </div>
              <div>
                <div className="big">{mem(u.avg_used)}</div>
                <div className="meta">memory used on average · {mem(u.peak_used)} peak</div>
              </div>
              <div>
                <div className="big" style={u.peak_swap >= 4 * 2 ** 30 ? { color: "var(--alert)" } : undefined}>{mem(u.peak_swap)}</div>
                <div className="meta">swap peak · grew during {hours(u.growth_hours)}</div>
              </div>
              {u.tight_known_hours > 0 ? (
                <div>
                  <div className="big">{hours(u.tight_hours)}</div>
                  <div className="meta">under memory pressure</div>
                </div>
              ) : null}
              <div>
                <div className="big">{hours(u.hours)}</div>
                <div className="meta">of history</div>
              </div>
            </div>
          </div>

          <div className="grid fill" style={{ gridTemplateColumns: "minmax(0, 1.9fr) minmax(260px, 1fr)" }}>
            <div className="pane">
              <div className="pane-h">
                <Seg value={tab} onChange={setTab} options={TABS} />
              </div>
              {tab === "groups" ? <Groups list={u.groups} /> : tab === "commands" ? <Commands list={data!.costs.filter((c) => c.kind === "command")} /> : <Containers list={u.containers} docker={u.docker} />}
            </div>

            <div className="pane">
              <div className="pane-h">
                <span className="pane-t">What to fix</span>
              </div>
              <div className="scroll" style={{ paddingBottom: 8 }}>
                {data!.hints.length === 0 ? (
                  <div className="empty">Nothing stands out in this window.</div>
                ) : (
                  data!.hints.map((h, i) => (
                    <div key={i} className={`note ${h.level}`}>
                      {h.text}
                      {h.action === "docker-release" ? (
                        <div style={{ marginTop: 6 }}>
                          <button className="btn glass" onClick={() => action.ask("Give Docker's memory back", { action: "docker-release" })}>
                            Free it now
                          </button>
                        </div>
                      ) : null}
                    </div>
                  ))
                )}
              </div>
            </div>
          </div>
        </>
      )}
      {action.element}
    </div>
  );
}

type GCol = "name" | "core_h" | "gb_h" | "avg" | "peak" | "swap";
const GCOLS = "minmax(0, 1fr) 76px 76px 76px 76px 96px";

function Groups({ list }: { list: GroupUsage[] }) {
  const [sort, by] = useSort<GCol>("gb_h");
  const rows = sortBy(list, sort, {
    name: (g) => g.label,
    core_h: (g) => g.core_h,
    gb_h: (g) => g.gb_h,
    avg: (g) => g.avg,
    peak: (g) => g.peak,
    swap: (g) => g.held_in_growth,
  });
  const maxM = Math.max(...list.map((g) => g.gb_h), 1e-9);
  return (
    <div className="tbl" style={{ ["--cols" as string]: GCOLS }}>
      <div className="th">
        <SortHead k="name" s={sort} by={by}>{list.length} groups</SortHead>
        <SortHead k="core_h" s={sort} by={by} num>CPU core-h</SortHead>
        <SortHead k="gb_h" s={sort} by={by} num>Mem GB-h</SortHead>
        <SortHead k="avg" s={sort} by={by} num>Average</SortHead>
        <SortHead k="peak" s={sort} by={by} num>Peak</SortHead>
        <SortHead k="swap" s={sort} by={by} num>Swap grew</SortHead>
      </div>
      <div className="scroll">
        {rows.map((g) => (
          <div key={`${g.category}-${g.label}`} className="tr">
            <div className="cell">
              <span className="dot" style={{ background: tint(g.category, 0.9) }} />
              <div style={{ minWidth: 0 }}>
                <div className="ellipsis strong">{g.label}</div>
                <div className="meta">
                  {CATEGORY_TITLES[g.category] ?? g.category} · {cores(g.avg_cores)} cores avg, {cores(g.peak_cores)} peak
                </div>
              </div>
            </div>
            <span className="num">{g.core_h.toFixed(1)}</span>
            <div className="val">
              <span className="num strong">{g.gb_h.toFixed(1)}</span>
              <Bar frac={g.gb_h / maxM} />
            </div>
            <span className="num">{mem(g.avg)}</span>
            <span className="num">{mem(g.peak)}</span>
            <span className="num">{g.held_in_growth ? mem(g.held_in_growth) : "–"}</span>
          </div>
        ))}
      </div>
      <div className="th" style={{ boxShadow: "inset 0 0.5px 0 var(--hair-2)" }}>
        <span className="ellipsis">Core-h: a core busy for an hour · GB-h: 1 GB held for an hour · Swap grew: what it held while macOS swapped</span>
      </div>
    </div>
  );
}

type CCol = "name" | "runs" | "core_h" | "gb_h" | "peak" | "flags";
const CCOLS = "minmax(0, 1fr) 52px 76px 76px 76px 120px";

function Commands({ list }: { list: Cost[] }) {
  const [sort, by] = useSort<CCol>("core_h");
  const flags = (c: Cost) => c.saturated_runs + c.squeeze_runs + c.slowed_runs + c.leak_runs;
  const rows = sortBy(list, sort, {
    name: (c) => c.label,
    runs: (c) => c.runs,
    core_h: (c) => c.core_h,
    gb_h: (c) => c.gb_h,
    peak: (c) => c.peak_mem,
    flags,
  });
  const maxC = Math.max(...list.map((c) => c.core_h), 1e-9);
  return (
    <div className="tbl" style={{ ["--cols" as string]: CCOLS }}>
      <div className="th">
        <SortHead k="name" s={sort} by={by}>{list.length} kinds of command</SortHead>
        <SortHead k="runs" s={sort} by={by} num>Runs</SortHead>
        <SortHead k="core_h" s={sort} by={by} num>CPU core-h</SortHead>
        <SortHead k="gb_h" s={sort} by={by} num>Mem GB-h</SortHead>
        <SortHead k="peak" s={sort} by={by} num>Peak mem</SortHead>
        <SortHead k="flags" s={sort} by={by} num>Flagged</SortHead>
      </div>
      <div className="scroll">
        {rows.length === 0 ? (
          <div className="empty">No commands recorded in this window.</div>
        ) : (
          rows.map((c) => (
            <div key={`${c.label}-${c.project}`} className="tr">
              <div className="cell">
                <Kind category="devtool" />
                <div style={{ minWidth: 0 }}>
                  <div className="ellipsis strong">{c.label}</div>
                  <div className="meta ellipsis">
                    {c.project ?? "no project"}
                    {c.running ? " · running now" : ""} · usually peaks at {mem(c.avg_peak_mem)}
                  </div>
                </div>
              </div>
              <span className="num">{c.runs}</span>
              <div className="val">
                <span className="num strong">{c.core_h.toFixed(2)}</span>
                <Bar frac={c.core_h / maxC} />
              </div>
              <span className="num">{c.gb_h.toFixed(1)}</span>
              <span className="num">{mem(c.peak_mem)}</span>
              <span className="meta ellipsis" style={{ textAlign: "right" }}>
                {[
                  c.saturated_runs ? `saturated ×${c.saturated_runs}` : "",
                  c.squeeze_runs ? `squeezed ×${c.squeeze_runs}` : "",
                  c.slowed_runs ? `slowed ×${c.slowed_runs}` : "",
                  c.leak_runs ? `growing ×${c.leak_runs}` : "",
                ]
                  .filter(Boolean)
                  .join(", ") || "–"}
              </span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

type KCol = "name" | "gb_h" | "avg" | "peak" | "core_h";
const KCOLS = "minmax(0, 1fr) 76px 76px 76px 76px";

function Containers({ list, docker }: { list: ContainerUsage[]; docker: Data["usage"]["docker"] }) {
  const [sort, by] = useSort<KCol>("gb_h");
  const rows = sortBy(list, sort, {
    name: (c) => c.name,
    gb_h: (c) => c.gb_h,
    avg: (c) => c.avg,
    peak: (c) => c.peak,
    core_h: (c) => c.core_h,
  });
  return (
    <div className="tbl" style={{ ["--cols" as string]: KCOLS }}>
      {docker ? (
        <div className="note">
          Docker's VM: {docker.vm_gb_h.toFixed(1)} GB-h · its containers: {docker.containers_gb_h.toFixed(1)} GB-h. The VM held {mem(docker.extra_avg)} more than
          its containers on average ({mem(docker.extra_peak)} at most).
        </div>
      ) : null}
      <div className="th">
        <SortHead k="name" s={sort} by={by}>{list.length} containers</SortHead>
        <SortHead k="gb_h" s={sort} by={by} num>Mem GB-h</SortHead>
        <SortHead k="avg" s={sort} by={by} num>Average</SortHead>
        <SortHead k="peak" s={sort} by={by} num>Peak</SortHead>
        <SortHead k="core_h" s={sort} by={by} num>CPU core-h</SortHead>
      </div>
      <div className="scroll">
        {rows.length === 0 ? (
          <div className="empty">No containers recorded in this window yet.</div>
        ) : (
          rows.map((c) => (
            <div key={c.name} className="tr">
              <div className="cell">
                <Kind category="service" />
                <div style={{ minWidth: 0 }}>
                  <div className="ellipsis strong">{c.name}</div>
                  <div className="meta ellipsis">{c.image}</div>
                </div>
              </div>
              <span className="num strong">{c.gb_h.toFixed(2)}</span>
              <span className="num">{mem(c.avg)}</span>
              <span className="num">{mem(c.peak)}</span>
              <span className="num">{c.core_h.toFixed(2)}</span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

function hours(h: number): string {
  if (h < 1) return `${Math.round(h * 60)} min`;
  return `${h.toFixed(1)} h`;
}
