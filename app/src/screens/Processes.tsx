import { useMemo, useState } from "react";
import { CATEGORY_ICON, Icon, Live, useAction } from "../components/ui";
import { CATEGORY_TITLES, cores, mem } from "../format";
import type { Category, Group, Snapshot } from "../types";

export function Processes({ snap, onChanged }: { snap: Snapshot; onChanged: () => void }) {
  const [filter, setFilter] = useState<Category | "all">("all");
  const [open, setOpen] = useState<string | null>(null);
  const action = useAction(onChanged);

  // Chips come from what is actually running, never a fixed list.
  const cats = snap.categories.filter((c) => c.count > 0);
  const agentProject = useMemo(() => {
    const m = new Map<number, string>();
    for (const a of snap.agents) m.set(a.pid, `${a.label}${a.project ? ` · ${a.project}` : ""}`);
    return m;
  }, [snap.agents]);

  const groups = snap.groups.filter((g) => filter === "all" || g.category === filter);
  const shown = filter === "all" ? collapseSmall(groups) : groups;

  return (
    <>
      <div className="head">
        <div className="h1">Processes</div>
        <Live ts={snap.ts} label={`${snap.process_count} running`} />
      </div>
      <div className="chips" style={{ marginBottom: 14 }}>
        <button className={`chip${filter === "all" ? " on" : ""}`} onClick={() => setFilter("all")}>All</button>
        {cats.map((c) => (
          <button key={c.category} className={`chip${filter === c.category ? " on" : ""}`} onClick={() => setFilter(c.category)}>
            {c.title}
            <b>{c.count}</b>
          </button>
        ))}
      </div>

      <div className="r head-row m">
        <span>Grouped automatically</span>
        <span>Cores</span>
        <span>Memory</span>
      </div>
      <div className="g" style={{ padding: "4px 16px 6px" }}>
        <div className="list">
          {shown.map((g) => {
            const key = g.category + "/" + g.label;
            const isOpen = open === key;
            return (
              <GroupRows
                key={key}
                g={g}
                open={isOpen}
                toggle={() => setOpen(isOpen ? null : key)}
                agentProject={agentProject}
                onKill={(pid, name) => action.ask(`Stop ${name}`, { action: "kill", pid })}
                onKillGroup={() => action.ask(`Stop all of ${g.label}`, { action: "kill-group", label: g.label })}
              />
            );
          })}
        </div>
      </div>
      {action.element}
    </>
  );
}

function GroupRows({
  g,
  open,
  toggle,
  agentProject,
  onKill,
  onKillGroup,
}: {
  g: Group;
  open: boolean;
  toggle: () => void;
  agentProject: Map<number, string>;
  onKill: (pid: number, name: string) => void;
  onKillGroup: () => void;
}) {
  const sub = [
    g.count > 1 ? `${g.count} processes` : null,
    g.projects.length ? g.projects.slice(0, 2).join(", ") : null,
    g.ports.length ? `${g.ports.length} port${g.ports.length > 1 ? "s" : ""}` : null,
  ]
    .filter(Boolean)
    .join(" · ");
  const canAct = g.category !== "system";
  return (
    <>
      <div className={`r clickable${open ? " sel" : ""}`} onClick={toggle}>
        <div className="row">
          <span className="ico"><Icon name={CATEGORY_ICON[g.category]} /></span>
          <div style={{ minWidth: 0 }}>
            <div className="row" style={{ gap: 8 }}>
              <span className="tb ellipsis">{g.label}</span>
              {g.orphans > 0 ? <span className="tag">{g.orphans} orphaned</span> : null}
            </div>
            <div className="m ellipsis">{CATEGORY_TITLES[g.category]}{sub ? ` · ${sub}` : ""}</div>
          </div>
        </div>
        <span className="v">{cores(g.cores)}</span>
        <span className="v">{mem(g.mem)}</span>
      </div>
      {open
        ? g.procs.slice(0, 12).map((p) => (
            <div key={p.pid} className="r ind">
              <div className="row">
                <span className="t ellipsis" title={p.path}>{p.name}</span>
                {p.ports.slice(0, 3).map((port) => (
                  <span key={port} className="port">:{port}</span>
                ))}
                {p.agent !== null && agentProject.has(p.agent) ? <span className="tag w">{agentProject.get(p.agent)}</span> : null}
                {p.orphan ? <span className="tag">No parent</span> : null}
                <span className="sp" />
                {canAct ? (
                  <button className="btn ghost small" onClick={() => onKill(p.pid, p.name)}>Stop</button>
                ) : null}
              </div>
              <span className="v">{cores(p.cores)}</span>
              <span className="m">{mem(p.mem)}</span>
            </div>
          ))
        : null}
      {open && g.procs.length > 12 ? (
        <div className="r ind m">
          <span>+ {g.procs.length - 12} more</span>
          <span />
          <span />
        </div>
      ) : null}
      {open && canAct && g.count > 1 && !g.label.startsWith("Other ") ? (
        <div className="row ind" style={{ justifyContent: "flex-end" }}>
          <button className="btn ghost small" onClick={onKillGroup}>Stop all {g.count}</button>
        </div>
      ) : null}
    </>
  );
}

/** In the "All" view, tiny groups fold into one line per category so the list stays short. */
function collapseSmall(groups: Group[]): Group[] {
  const big: Group[] = [];
  const small = new Map<Category, Group>();
  for (const g of groups) {
    if (g.cores >= 0.05 || g.mem >= 400 * 2 ** 20 || g.orphans > 0 || g.category === "agent") {
      big.push(g);
      continue;
    }
    const s = small.get(g.category);
    if (s) {
      s.cores += g.cores;
      s.mem += g.mem;
      s.count += g.count;
      s.procs.push(...g.procs);
      s.ports.push(...g.ports);
    } else {
      small.set(g.category, { ...g, label: `Other ${CATEGORY_TITLES[g.category].toLowerCase()}`, procs: [...g.procs], ports: [...g.ports], projects: [] });
    }
  }
  const rest = [...small.values()].map((g) => ({ ...g, procs: g.procs.sort((a, b) => b.cores - a.cores) }));
  return [...big, ...rest].sort((a, b) => b.cores - a.cores);
}
