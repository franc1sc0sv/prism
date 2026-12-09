import { useMemo, useState } from "react";
import { Bar, Icon, Kind, Load, Search, SortHead, Status, sortBy, useAction, useSort } from "../components/ui";
import { CATEGORY_TITLES, cores, load, mem } from "../format";
import { mergeByLabel, vmInRam, type Thing } from "../model";
import type { Category, Snapshot } from "../types";

type Col = "name" | "kind" | "cores" | "mem";
const COLS = "minmax(0, 1fr) 110px 92px 92px 84px";

export function Processes({ snap, initialQuery, onChanged }: { snap: Snapshot; initialQuery: string; onChanged: () => void }) {
  const [filter, setFilter] = useState<Category | "all">("all");
  const [sort, by] = useSort<Col>("mem");
  const [query, setQuery] = useState(initialQuery);
  const [open, setOpen] = useState<string | null>(initialQuery || null);
  const action = useAction(onChanged);

  const agentName = useMemo(() => {
    const m = new Map<number, string>();
    for (const a of snap.agents) m.set(a.pid, a.project ?? a.label);
    return m;
  }, [snap.agents]);

  // Chips come from what is actually running, never a fixed list.
  const cats = snap.categories.filter((c) => c.count > 0);
  const q = query.trim().toLowerCase();

  let things = mergeByLabel(snap.groups.filter((g) => filter === "all" || g.category === filter));
  if (q) {
    things = things
      .map((t) => {
        if (t.label.toLowerCase().includes(q) || t.projects.some((p) => p.toLowerCase().includes(q))) return t;
        const procs = t.procs.filter((p) => p.name.toLowerCase().includes(q) || String(p.pid) === q);
        return procs.length ? { ...t, procs } : null;
      })
      .filter((t): t is Thing => t !== null);
  } else if (filter === "all") {
    things = collapseSmall(things);
  }
  things = sortBy(things, sort, {
    name: (t) => t.label.toLowerCase(),
    kind: (t) => CATEGORY_TITLES[t.category] ?? t.category,
    cores: (t) => t.cores,
    mem: (t) => t.mem,
  });
  const maxC = Math.max(...things.map((t) => t.cores), 0.01);
  const maxM = Math.max(...things.map((t) => t.mem), 1);

  return (
    <div className="page">
      <div className="top">
        <div className="title">Processes</div>
        <span className="sp" />
        <Search value={query} onChange={setQuery} placeholder="Search apps, projects, processes" />
      </div>

      <div className="chips">
        <button className={`chip${filter === "all" ? " on" : ""}`} onClick={() => setFilter("all")}>
          All<b>{snap.process_count}</b>
        </button>
        {cats.map((c) => (
          <button key={c.category} className={`chip${filter === c.category ? " on" : ""}`} onClick={() => setFilter(c.category)}>
            {c.title}
            <b>{c.count}</b>
          </button>
        ))}
      </div>

      <div className="pane fill">
        <div className="tbl" style={{ ["--cols" as string]: COLS }}>
          <div className="th">
            <SortHead k="name" s={sort} by={by}>{things.length} groups · grouped automatically</SortHead>
            <SortHead k="kind" s={sort} by={by}>Kind</SortHead>
            <SortHead k="cores" s={sort} by={by} num>CPU</SortHead>
            <SortHead k="mem" s={sort} by={by} num>Memory</SortHead>
            <span />
          </div>
          <div className="scroll">
            {things.length === 0 ? (
              <div className="empty">Nothing matches “{query}”.</div>
            ) : (
              things.map((t) => (
                <Rows
                  key={t.key}
                  t={t}
                  open={open === t.key || (!!q && t.procs.length <= 3)}
                  toggle={() => setOpen(open === t.key ? null : t.key)}
                  maxC={maxC}
                  maxM={maxM}
                  agentName={agentName}
                  sortCores={sort.key === "cores"}
                  ram={vmInRam(t, snap.docker)}
                  onKill={(pid, name) => action.ask(`Stop ${name}`, { action: "kill", pid })}
                  onKillAll={() => action.ask(`Stop all of ${t.label}`, { action: "kill-group", label: t.label })}
                />
              ))
            )}
          </div>
          <div className="th" style={{ boxShadow: "inset 0 0.5px 0 var(--hair-2)" }}>
            <span>
              {snap.process_count} processes · {cores(snap.cpu.busy)} of {snap.cpu.cores} cores busy
            </span>
            <span />
            <span className="num">{cores(things.reduce((a, t) => a + t.cores, 0))}</span>
            <span className="num">{mem(things.reduce((a, t) => a + t.mem, 0))}</span>
            <Status ts={snap.ts} label="Live" />
          </div>
        </div>
      </div>
      {action.element}
    </div>
  );
}

function Rows({
  t,
  open,
  toggle,
  maxC,
  maxM,
  agentName,
  sortCores,
  ram,
  onKill,
  onKillAll,
}: {
  t: Thing;
  open: boolean;
  toggle: () => void;
  maxC: number;
  maxM: number;
  agentName: Map<number, string>;
  onKill: (pid: number, name: string) => void;
  onKillAll: () => void;
  sortCores: boolean;
  ram: number | null;
}) {
  const canAct = t.category !== "system" && !t.key.startsWith("other:");
  const procs = [...t.procs].sort((a, b) => (sortCores ? b.cores - a.cores : b.mem - a.mem));
  const meta = [t.count > 1 ? plural(t.count, "process", "processes") : null, t.projects.slice(0, 2).join(", ") || null, t.ports.length ? plural(new Set(t.ports).size, "port") : null, ram !== null ? `${mem(ram)} of it in RAM, the rest compressed or swapped` : null]
    .filter(Boolean)
    .join(" · ");
  return (
    <>
      <div className={`tr click${open ? " open" : ""}`} onClick={toggle}>
        <div className="cell">
          <Icon name="chevron" className="chev" />
          <Kind category={t.category} />
          <span className="t ellipsis">{t.label}</span>
          {t.orphans > 0 ? <span className="tag alert">{t.orphans} orphaned</span> : null}
          <span className="meta ellipsis">{meta}</span>
        </div>
        <span className="meta ellipsis">{CATEGORY_TITLES[t.category]}</span>
        <Value text={load(t.cores)} frac={t.cores / maxC} />
        <Value text={mem(t.mem)} frac={t.mem / maxM} />
        <div className="act" onClick={(e) => e.stopPropagation()}>
          {canAct ? (
            t.count > 1 ? (
              <button className="btn glass sm" onClick={onKillAll}>Stop all</button>
            ) : (
              <button className="btn glass sm" onClick={() => onKill(t.procs[0].pid, t.label)}>Stop</button>
            )
          ) : null}
        </div>
      </div>
      {open && t.count > 1
        ? procs.slice(0, 20).map((p) => (
            <div key={p.pid} className="tr child">
              <div className="cell" style={{ paddingLeft: 50 }}>
                <span className="ellipsis" title={p.path}>{p.name}</span>
                <span className="mono dim">{p.pid}</span>
                {p.ports.slice(0, 3).map((port) => (
                  <span key={port} className="port">:{port}</span>
                ))}
                {p.agent !== null && agentName.has(p.agent) ? <span className="tag">from {agentName.get(p.agent)}</span> : null}
                {p.orphan ? <span className="tag alert">no parent</span> : null}
              </div>
              <span />
              <Load c={p.cores} />
              <span className="num">{mem(p.mem)}</span>
              <div className="act">
                {canAct ? <button className="btn glass sm" onClick={() => onKill(p.pid, p.name)}>Stop</button> : null}
              </div>
            </div>
          ))
        : null}
      {open && procs.length > 20 ? (
        <div className="tr child">
          <span className="meta" style={{ paddingLeft: 50 }}>and {procs.length - 20} more</span>
        </div>
      ) : null}
    </>
  );
}

function Value({ text, frac }: { text: string; frac: number }) {
  return (
    <div className="val">
      <span className="num">{text}</span>
      <Bar frac={frac} />
    </div>
  );
}

/** In the "All" view, small groups fold into one row per kind so the list stays readable. */
function collapseSmall(things: Thing[]): Thing[] {
  const big: Thing[] = [];
  const small = new Map<Category, Thing>();
  for (const t of things) {
    if (t.cores >= 0.05 || t.mem >= 300 * 2 ** 20 || t.orphans > 0 || t.category === "agent") {
      big.push(t);
      continue;
    }
    const s = small.get(t.category);
    if (s) {
      s.cores += t.cores;
      s.mem += t.mem;
      s.count += t.count;
      s.procs.push(...t.procs);
      s.ports.push(...t.ports);
    } else {
      small.set(t.category, {
        ...t,
        key: `other:${t.category}`,
        label: `Other ${CATEGORY_TITLES[t.category].toLowerCase()}`,
        procs: [...t.procs],
        ports: [...t.ports],
        projects: [],
      });
    }
  }
  return [...big, ...small.values()];
}


function plural(n: number, one: string, many = `${one}s`) {
  return `${n} ${n === 1 ? one : many}`;
}
