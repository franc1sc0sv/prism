import { useEffect, useMemo, useState } from "react";
import { api } from "../api";
import { Bar, Kind, Search, Seg, SortHead, Status, sortBy, useSize, useSort } from "../components/ui";
import { cores, mem } from "../format";
import { FLAG_SHORT, avgCores, busyShare, causeShare, coreTime, duration, matches, mostAtOnce, running, span, title, worst, type Filter } from "../sessions";
import type { Session, SessionDetail, SessionSample, Snapshot } from "../types";

const COLS = "minmax(0, 1fr) 64px 84px 64px 92px";
const DAY = 86400;

const KIND_WORD = { agent: "AI session", command: "Command", app: "App" } as const;

/** When it ran: "running · 12 min", "14:02 · 18 min", "Mon 09:10 · 2.1 h". */
function when(s: Session, now: number): string {
  if (running(s)) return `running · ${span(now - s.start)}`;
  const d = new Date(s.start * 1000);
  const today = new Date(now * 1000).toDateString() === d.toDateString();
  const at = today
    ? d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
    : d.toLocaleDateString([], { weekday: "short" }) + " " + d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return `${at} · ${span(duration(s))}`;
}

/** Work first (running, then finished, newest first); apps, which run for days, after it. */
function order(list: Session[]): Session[] {
  const rank = (s: Session) => (s.kind === "app" ? 2 : running(s) ? 0 : 1);
  return [...list].sort((a, b) => rank(a) - rank(b) || (rank(a) === 1 ? (b.end ?? 0) - (a.end ?? 0) : b.cpu_s - a.cpu_s));
}

export function Sessions({ snap, initial }: { snap: Snapshot; initial?: string }) {
  const [list, setList] = useState<Session[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [filter, setFilter] = useState<Filter>("all");
  const [query, setQuery] = useState("");
  // "auto": work first, then apps; any column header sorts by it instead.
  const [sort, by] = useSort<"auto" | "name" | "time" | "cpu" | "mem" | "busy">("auto");
  const [picked, setPicked] = useState<string | null>(initial || null);
  const [detail, setDetail] = useState<SessionDetail | null>(null);
  const now = snap.ts;

  // The list refreshes every 5 s while this screen is open.
  useEffect(() => {
    let alive = true;
    let timer: number | undefined;
    const load = async () => {
      try {
        const v = await api.sessions(Math.floor(Date.now() / 1000) - DAY);
        if (alive) {
          setList(v);
          setLoaded(true);
        }
      } catch {
        if (alive) setLoaded(true);
      }
      timer = window.setTimeout(load, 5000);
    };
    load();
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, []);

  const shown = useMemo(
    () =>
      sortBy(order(list.filter((s) => matches(s, filter, query))), sort, {
        name: (s) => title(s).toLowerCase(),
        time: (s) => duration(s),
        cpu: (s) => s.cpu_s,
        mem: (s) => s.peak_mem,
        busy: (s) => busyShare(s),
      }),
    [list, filter, query, sort],
  );
  const current = picked && list.some((s) => s.id === picked) ? picked : (shown.find((s) => s.flags.length) ?? shown[0])?.id ?? null;

  // The open session's timeline; refreshed while it is still running.
  useEffect(() => {
    if (!current) {
      setDetail(null);
      return;
    }
    let alive = true;
    let timer: number | undefined;
    const load = async () => {
      try {
        const d = await api.session(current);
        if (!alive) return;
        setDetail(d);
        if (d.session && running(d.session)) timer = window.setTimeout(load, 3000);
      } catch {
        if (alive) setDetail(null);
      }
    };
    load();
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [current]);

  const live = list.filter(running);
  const finished = list.filter((s) => !running(s));
  const slowed = finished.filter((s) => s.flags.some((f) => f.id === "slowed" || f.id === "memory"));
  const causes = list.filter((s) => s.flags.some((f) => f.id === "cause"));
  const unusual = list.filter((s) => s.flags.some((f) => ["heavier", "bigger", "slower", "leak", "hog"].includes(f.id)));
  const peak = mostAtOnce(list);
  const maxCpu = Math.max(...shown.map((s) => s.cpu_s), 1e-9);

  return (
    <div className="page">
      <div className="top">
        <div className="title">Sessions</div>
        <span className="sp" />
        <Search value={query} onChange={setQuery} placeholder="Command, app, project" />
        <Seg
          value={filter}
          onChange={setFilter}
          options={[
            { id: "all", label: "All" },
            { id: "agent", label: "AI" },
            { id: "command", label: "Commands" },
            { id: "app", label: "Apps" },
            { id: "issues", label: "Issues" },
          ]}
        />
      </div>

      <div className="pane strip">
        <div>
          <div className="big">{live.length}</div>
          <div className="meta">running now</div>
        </div>
        <div>
          <div className="big">{finished.length}</div>
          <div className="meta">finished in 24 h</div>
        </div>
        <div>
          <div className="big" style={slowed.length ? { color: "var(--alert)" } : undefined}>{slowed.length}</div>
          <div className="meta">slowed by a busy Mac</div>
        </div>
        <div>
          <div className="big" style={causes.length ? { color: "var(--alert)" } : undefined}>{causes.length}</div>
          <div className="meta">saturating the Mac</div>
        </div>
        <div>
          <div className="big" style={unusual.length ? { color: "var(--alert)" } : undefined}>{unusual.length}</div>
          <div className="meta">unusual runs</div>
        </div>
        <div>
          <div className="big">{peak.count}</div>
          <div className="meta">
            most at once{peak.count > 1 ? ` · ${new Date(peak.at * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}` : ""}
          </div>
        </div>
      </div>

      <div className="split fill">
        <div className="pane">
          {!loaded ? (
            <div className="empty">Reading recordings…</div>
          ) : list.length === 0 ? (
            <div className="empty">
              <div>
                <div className="strong">Nothing recorded yet</div>
                AI sessions, commands and apps show up here as they run, with what they cost.
              </div>
            </div>
          ) : (
            <div className="tbl" style={{ ["--cols" as string]: COLS }}>
              <div className="th">
                <SortHead k="name" s={sort} by={by}>Session</SortHead>
                <SortHead k="time" s={sort} by={by} num>Time</SortHead>
                <SortHead k="cpu" s={sort} by={by} num>CPU</SortHead>
                <SortHead k="mem" s={sort} by={by} num>Memory</SortHead>
                <SortHead k="busy" s={sort} by={by} num>Busy Mac</SortHead>
              </div>
              <div className="scroll">
                {shown.length === 0 ? (
                  <div className="empty">Nothing matches.</div>
                ) : (
                  shown.map((s) => <Row key={s.id} s={s} now={now} maxCpu={maxCpu} on={s.id === current} pick={() => setPicked(s.id)} />)
                )}
              </div>
              <div className="th" style={{ boxShadow: "inset 0 0.5px 0 var(--hair-2)" }}>
                <span>
                  {shown.length} sessions · last 24 h
                </span>
                <span />
                <span />
                <span />
                <Status ts={snap.ts} label="Recording" />
              </div>
            </div>
          )}
        </div>
        <div className="pane detail">
          {detail?.session ? <Detail key={detail.session.id} d={detail} now={now} cores={snap.cpu.cores} pick={setPicked} /> : <div className="empty">Pick a session to see its life.</div>}
        </div>
      </div>
    </div>
  );
}

function Row({ s, now, maxCpu, on, pick }: { s: Session; now: number; maxCpu: number; on: boolean; pick: () => void }) {
  const level = worst(s);
  const share = busyShare(s);
  return (
    <div className={`tr click${on ? " open" : ""}`} onClick={pick}>
      <div className="cell">
        <Kind category={s.kind === "agent" ? "agent" : s.category} />
        <div style={{ minWidth: 0 }}>
          <div className="ellipsis">
            <span className="t">{title(s)}</span>
            {s.parent ? <span className="meta"> · in an AI session</span> : null}
          </div>
          <div className="meta ellipsis">
            {running(s) ? <span className="dot live" /> : null}
            {when(s, now)}
            {level ? <span className={`flag ${level}`}>{FLAG_SHORT[s.flags[0].id] ?? s.flags[0].id}</span> : null}
          </div>
        </div>
      </div>
      <span className="num meta">{span(duration(s))}</span>
      <div className="val">
        <span className="num">{coreTime(s.cpu_s)}</span>
        <Bar frac={s.cpu_s / maxCpu} />
      </div>
      <span className="num">{mem(s.peak_mem)}</span>
      <div className="cell" style={{ gap: 6 }} title="Share of this session during which the Mac's CPU was saturated">
        <Bar frac={share} alert={share >= 0.25} />
        <span className="meta num" style={{ width: 30 }}>{Math.round(share * 100)}%</span>
      </div>
    </div>
  );
}

function Detail({ d, now, cores: total, pick }: { d: SessionDetail; now: number; cores: number; pick: (id: string) => void }) {
  const s = d.session;
  const [metric, setMetric] = useState<"cpu" | "mem">("cpu");
  const u = d.usual;
  const sub = [KIND_WORD[s.kind], s.host, s.pid ? `pid ${s.pid}` : null].filter(Boolean).join(" · ");
  const otherMax = Math.max(...s.others.map((o) => o.cpu_s), 1e-9);

  return (
    <div className="detail-body">
      <div className="d-head">
        <Kind category={s.kind === "agent" ? "agent" : s.category} />
        <div style={{ minWidth: 0, flex: 1 }}>
          <div className="pane-t ellipsis">{title(s)}</div>
          <div className="meta ellipsis">{sub}</div>
        </div>
        <span className="meta">{when(s, now)}</span>
      </div>

      <div className="facts">
        <div>
          <b>{coreTime(s.cpu_s)}</b>
          <span>CPU used</span>
          <i>over {span(s.observed)}</i>
        </div>
        <div>
          <b>{cores(avgCores(s))}</b>
          <span>avg cores</span>
          <i>peak {cores(s.peak_cores)}</i>
        </div>
        <div>
          <b>{mem(s.peak_mem)}</b>
          <span>peak memory</span>
          <i>avg {mem(s.avg_mem)}</i>
        </div>
        <div>
          <b>{s.procs}</b>
          <span>processes</span>
          <i>{s.peak_procs} at once</i>
        </div>
      </div>

      <div className="d-sec">
        <span className="pane-s">{metric === "cpu" ? "Its cores against the whole Mac" : "Its memory"}</span>
        <span className="sp" />
        <Seg
          value={metric}
          onChange={setMetric}
          options={[
            { id: "cpu", label: "CPU" },
            { id: "mem", label: "Memory" },
          ]}
        />
      </div>
      <Timeline series={s.series ?? []} metric={metric} total={total} />

      <div className="d-sec">
        <span className="pane-s">What stood out</span>
      </div>
      {s.flags.length === 0 ? (
        <div className="note">{running(s) ? "Nothing unusual so far." : "Nothing unusual: it ran on a calm Mac and cost what it usually does."}</div>
      ) : (
        s.flags.map((f) => (
          <div key={f.id} className={`note ${f.level}`}>
            <span className={`flag ${f.level}`}>{FLAG_SHORT[f.id] ?? f.id}</span>
            {f.text}
          </div>
        ))
      )}

      {s.others.length ? (
        <>
          <div className="d-sec">
            <span className="pane-s">Using the CPU while the Mac was saturated ({span(s.busy_s)})</span>
            <span className="sp" />
            <span className="meta">this one: {Math.round(causeShare(s) * 100)}% of it</span>
          </div>
          {s.others.map((o) => (
            <div key={o.label} className="mini">
              <span className="ellipsis">{o.label}</span>
              <Bar frac={o.cpu_s / otherMax} />
              <span className="num meta">{coreTime(o.cpu_s)}</span>
            </div>
          ))}
        </>
      ) : null}

      {u ? (
        <>
          <div className="d-sec">
            <span className="pane-s">Compared with its usual run ({u.runs} earlier)</span>
          </div>
          <Compare label="CPU" now={s.cpu_s} usual={u.cpu_s} fmt={coreTime} />
          <Compare label="Peak memory" now={s.peak_mem} usual={u.peak_mem} fmt={mem} />
          {running(s) ? null : <Compare label="Time" now={duration(s)} usual={u.duration} fmt={span} />}
        </>
      ) : null}

      {d.children.length ? (
        <>
          <div className="d-sec">
            <span className="pane-s">What it ran ({d.children.length})</span>
          </div>
          {d.children.map((c) => (
            <div key={c.id} className="mini click" onClick={() => pick(c.id)}>
              <span className="ellipsis">
                {running(c) ? <span className="dot live" /> : null}
                {c.label}
                {c.flags.length ? <span className={`flag ${worst(c)}`}>{FLAG_SHORT[c.flags[0].id] ?? c.flags[0].id}</span> : null}
              </span>
              <span className="num meta">{running(c) ? "running" : span(duration(c))}</span>
              <span className="num meta">{coreTime(c.cpu_s)}</span>
            </div>
          ))}
        </>
      ) : null}
    </div>
  );
}

function Compare({ label, now, usual, fmt }: { label: string; now: number; usual: number; fmt: (v: number) => string }) {
  const ratio = usual > 0 ? now / usual : 1;
  const hi = Math.max(now, usual, 1e-9);
  return (
    <div className="cmp">
      <span className="meta">{label}</span>
      <div className="cmp-bars">
        <Bar frac={now / hi} alert={ratio >= 2} />
        <Bar frac={usual / hi} />
      </div>
      <span className="num">{fmt(now)}</span>
      <span className="num meta">usual {fmt(usual)}</span>
    </div>
  );
}

/** The session's cores (filled) against the whole Mac's busy cores (line); saturated stretches shaded. */
function Timeline({ series, metric, total }: { series: SessionSample[]; metric: "cpu" | "mem"; total: number }) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  const ok = series.length >= 2 && w > 0 && h > 0;
  const padL = 40;
  const padB = 14;
  const cw = Math.max(1, w - padL);
  const ch = Math.max(1, h - padB);
  const t0 = series[0]?.t ?? 0;
  const t1 = series[series.length - 1]?.t ?? 0;
  const x = (t: number) => padL + ((t - t0) / Math.max(1, t1 - t0)) * cw;
  const own = series.map((p) => (metric === "cpu" ? p.c : p.m));
  const hi = metric === "cpu" ? Math.max(total, ...series.map((p) => p.b), 1) : Math.max(...own, 1);
  const y = (v: number) => ch - (v / hi) * (ch - 6);
  const fmt = (v: number) => (metric === "cpu" ? cores(v) : mem(v));
  const sat = 0.9 * total;
  const bands: [number, number][] = [];
  if (metric === "cpu") {
    for (let i = 0; i < series.length; i++) {
      if (series[i].b < sat) continue;
      const a = i > 0 ? (series[i - 1].t + series[i].t) / 2 : series[i].t;
      const b = i + 1 < series.length ? (series[i].t + series[i + 1].t) / 2 : series[i].t;
      const last = bands[bands.length - 1];
      if (last && Math.abs(last[1] - a) < 1e-6) last[1] = b;
      else bands.push([a, b]);
    }
  }
  const clock = (t: number) =>
    new Date(t * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: t1 - t0 < 300 ? "2-digit" : undefined });
  const area = series.map((p, i) => `${x(p.t).toFixed(1)},${y(own[i]).toFixed(1)}`).join(" L");
  const mac = series.map((p) => `${x(p.t).toFixed(1)},${y(p.b).toFixed(1)}`).join(" L");
  return (
    <div className="timeline">
      <div className="plot" ref={ref}>
        {series.length < 2 ? (
          <div className="empty" style={{ height: "100%", padding: 8 }}>The timeline fills in as it runs.</div>
        ) : ok ? (
          <svg>
            {bands.map(([a, b], i) => (
              <rect key={i} x={x(a)} y={0} width={Math.max(1.5, x(b) - x(a))} height={ch} fill="rgba(255, 179, 196, 0.13)" />
            ))}
            {[0, 0.5, 1].map((f) => (
              <g key={f}>
                <line x1={padL} x2={w} y1={y(hi * f)} y2={y(hi * f)} stroke="rgba(255,255,255,0.08)" strokeDasharray={f ? "2 4" : undefined} />
                <text x={padL - 6} y={y(hi * f) + 3.5} textAnchor="end">{fmt(hi * f)}</text>
              </g>
            ))}
            <text x={padL} y={h - 1}>{clock(t0)}</text>
            <text x={w} y={h - 1} textAnchor="end">{clock(t1)}</text>
            <path d={`M${x(t0)},${ch} L${area} L${x(t1)},${ch} Z`} fill="rgba(201, 195, 255, 0.28)" />
            <path d={`M${area}`} fill="none" stroke="#e4e0ff" strokeWidth="1.5" strokeLinejoin="round" />
            {metric === "cpu" ? <path d={`M${mac}`} fill="none" stroke="rgba(255,255,255,0.45)" strokeWidth="1" strokeDasharray="3 3" /> : null}
          </svg>
        ) : null}
      </div>
      {metric === "cpu" && series.length >= 2 ? (
        <div className="legend">
          <span><i className="sw own" />this session</span>
          <span><i className="sw mac" />whole Mac</span>
          {bands.length ? <span><i className="sw sat" />saturated</span> : null}
        </div>
      ) : null}
    </div>
  );
}
