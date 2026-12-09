import { useState } from "react";
import { Icon, Kind, Load, SortHead, Status, sortBy, useAction, useSort } from "../components/ui";
import { KIND_TITLES, ago, mem } from "../format";
import { isLeftover } from "../model";
import type { Container, LocalService, ServiceGroup, Snapshot } from "../types";

type Col = "name" | "where" | "status" | "cores" | "mem";
const COLS = "minmax(0, 1fr) 140px 210px 56px 56px 72px 84px";

export function Services({ snap, onChanged }: { snap: Snapshot; onChanged: () => void }) {
  const [kind, setKind] = useState<string>("all");
  const [open, setOpen] = useState<Set<string>>(() => new Set(snap.services.slice(0, 2).map((s) => s.key)));
  const [sort, by] = useSort<Col>("mem");
  const action = useAction(onChanged);
  const d = snap.docker;

  const containers = new Map(d.containers.map((c) => [c.id, c]));
  const local = new Map(snap.local_services.map((l) => [l.pid, l]));
  const running = d.containers.filter((c) => c.state === "running").length + snap.local_services.length;
  const leftovers = d.containers.filter(isLeftover).length;
  const unhealthy = d.containers.filter((c) => c.health === "unhealthy").length;

  const kinds = new Map<string, number>();
  // Only what is running; stopped containers are not using anything.
  const live = snap.services.filter((s) => s.running > 0);
  for (const s of live) kinds.set(s.kind, (kinds.get(s.kind) ?? 0) + s.running);
  const list = sortBy(
    live.filter((s) => kind === "all" || s.kind === kind),
    sort,
    {
      name: (s) => s.name.toLowerCase(),
      where: (s) => s.containers.length - s.local.length,
      status: (s) => s.running,
      cores: (s) => s.cores,
      mem: (s) => s.mem,
    },
  );

  const toggle = (k: string) =>
    setOpen((o) => {
      const n = new Set(o);
      if (n.has(k)) n.delete(k);
      else n.add(k);
      return n;
    });

  return (
    <div className="page">
      <div className="top">
        <div className="title">Services</div>
        <span className="sp" />
        <Status ts={snap.ts} label={d.status === "absent" ? "No Docker found · local only" : "Docker and local"} />
        {leftovers > 0 ? (
          <button className="btn" onClick={() => action.ask("Remove leftover containers", { action: "leftover-containers" })}>
            Clean up {leftovers} leftovers
          </button>
        ) : null}
      </div>

      <div className="pane strip">
        <div>
          <div className="big">{running}</div>
          <div className="meta">running</div>
        </div>
        <div>
          <div className="big" style={leftovers ? { color: "var(--alert)" } : undefined}>{leftovers}</div>
          <div className="meta">left over from tests</div>
        </div>
        <div>
          <div className="big" style={unhealthy ? { color: "var(--alert)" } : undefined}>{unhealthy}</div>
          <div className="meta">unhealthy</div>
        </div>
      </div>
      {d.status !== "absent" ? <DockerMemory d={d} onRelease={() => action.ask("Give Docker's memory back", { action: "docker-release" })} /> : null}

      <div className="chips">
        <button className={`chip${kind === "all" ? " on" : ""}`} onClick={() => setKind("all")}>All<b>{running}</b></button>
        {[...kinds.entries()].sort((a, b) => b[1] - a[1]).map(([k, n]) => (
          <button key={k} className={`chip${kind === k ? " on" : ""}`} onClick={() => setKind(k)}>
            {KIND_TITLES[k] ?? k}
            <b>{n}</b>
          </button>
        ))}
      </div>

      <div className="pane fill">
        {list.length === 0 ? (
          <div className="empty">
            <div>
              <div className="strong">No services running</div>
              Databases, containers and local servers show up here as soon as they start.
            </div>
          </div>
        ) : (
          <div className="tbl" style={{ ["--cols" as string]: COLS }}>
            <div className="th">
              <SortHead k="name" s={sort} by={by}>{list.length} services</SortHead>
              <SortHead k="where" s={sort} by={by}>Where</SortHead>
              <SortHead k="status" s={sort} by={by}>Status</SortHead>
              <span className="num">Age</span>
              <SortHead k="cores" s={sort} by={by} num>CPU</SortHead>
              <SortHead k="mem" s={sort} by={by} num>Memory</SortHead>
              <span />
            </div>
            <div className="scroll">
              {list.map((s) => (
                <Group
                  key={s.key}
                  s={s}
                  open={open.has(s.key)}
                  toggle={() => toggle(s.key)}
                  sortKey={sort.key}
                  locals={s.local.map((p) => local.get(p)).filter((l): l is LocalService => !!l)}
                  ctrs={s.containers.map((id) => containers.get(id)).filter((c): c is Container => !!c)}
                  onStop={(l) => action.ask(`Stop ${l.label}`, { action: "kill", pid: l.pid })}
                  onRemove={(c) => action.ask(`Remove ${c.name}`, { action: "remove-container", id: c.id })}
                />
              ))}
            </div>
          </div>
        )}
      </div>
      {action.element}
    </div>
  );
}

function Group({
  s,
  open,
  toggle,
  locals,
  ctrs,
  onStop,
  onRemove,
  sortKey,
}: {
  s: ServiceGroup;
  open: boolean;
  toggle: () => void;
  locals: LocalService[];
  ctrs: Container[];
  onStop: (l: LocalService) => void;
  onRemove: (c: Container) => void;
  sortKey: Col;
}) {
  const up = ctrs.filter((c) => c.state === "running");
  const where = [up.length ? `Docker ${up.length}` : null, locals.length ? `Local ${locals.length}` : null].filter(Boolean).join(" · ");
  // Inside a service, the column the table is sorted by decides; newest first otherwise.
  const key = (x: { cores: number | null; mem: number | null }) => (sortKey === "cores" ? (x.cores ?? -1) : (x.mem ?? -1));
  const byRes = sortKey === "cores" || sortKey === "mem";
  const sorted = [...up].sort((a, b) => (byRes ? key(b) - key(a) : 0) || b.created - a.created);
  const procs = byRes ? [...locals].sort((a, b) => key(b) - key(a)) : locals;
  return (
    <>
      <div className={`tr click${open ? " open" : ""}`} onClick={toggle}>
        <div className="cell">
          <Icon name="chevron" className="chev" />
          <Kind category="service" />
          <span className="t ellipsis">{s.name}</span>
          <span className="meta">{KIND_TITLES[s.kind] ? KIND_TITLES[s.kind].replace(/s$/, "") : ""}</span>
        </div>
        <span className="meta">{where}</span>
        <div className="cell" style={{ gap: 8 }}>
          <span className={`dot${s.running ? "" : " off"}`} />
          <span className="meta ellipsis">
            {s.running} running
          </span>
          {s.leftovers ? <span className="tag alert">{s.leftovers} leftover</span> : null}
        </div>
        <span />
        {locals.length || up.some((c) => c.cores !== null) ? <Load c={s.cores} /> : <span className="num dim">—</span>}
        <span className="num">{s.mem ? mem(s.mem) : "—"}</span>
        <span />
      </div>
      {open
        ? [
            ...procs.map((l) => (
              <div key={`l${l.pid}`} className="tr child">
                <div className="cell" style={{ paddingLeft: 50 }}>
                  <span className="ellipsis">{l.label}</span>
                  {l.ports.slice(0, 3).map((p) => (
                    <span key={p} className="port">:{p}</span>
                  ))}
                </div>
                <span className="meta ellipsis">Local · {l.started_by}</span>
                <div className="cell" style={{ gap: 8 }}>
                  <span className="dot" />
                  <span className="meta">Running</span>
                </div>
                <span className="num dim">—</span>
                <Load c={l.cores} />
                <span className="num">{mem(l.mem)}</span>
                <div className="act">
                  <button className="btn glass sm" onClick={() => onStop(l)}>Stop</button>
                </div>
              </div>
            )),
            ...sorted.map((c) => <ContainerRow key={c.id} c={c} onRemove={() => onRemove(c)} />),
          ]
        : null}
    </>
  );
}

function ContainerRow({ c, onRemove }: { c: Container; onRemove: () => void }) {
  const running = c.state === "running";
  const left = isLeftover(c);
  const status = c.health === "unhealthy" ? "Unhealthy" : running ? "Running" : c.state === "exited" ? "Stopped" : cap(c.state);
  return (
    <div className="tr child">
      <div className="cell" style={{ paddingLeft: 50 }}>
        <span className={`ellipsis${running ? "" : " dim"}`} title={c.image}>{c.name}</span>
        {c.ports.slice(0, 2).map((p) => (
          <span key={p.host_port} className="port">:{p.host_port}</span>
        ))}
      </div>
      <span className="meta ellipsis">{c.compose_project ? `Docker · ${c.compose_project}` : "Docker"}</span>
      <div className="cell" style={{ gap: 8 }}>
        <span className={`dot${c.health === "unhealthy" ? " alert" : running ? "" : " off"}`} />
        <span className="meta">{status}</span>
        {left ? <span className="tag alert">Leftover</span> : null}
      </div>
      <span className="num meta">{ago(c.created)}</span>
      {c.cores !== null ? <Load c={c.cores} /> : <span className="num dim">—</span>}
      <span className="num">{c.mem !== null ? mem(c.mem) : <span className="dim">—</span>}</span>
      <div className="act">
        <button className="btn glass sm" onClick={onRemove}>Remove</button>
      </div>
    </div>
  );
}

/** Where Docker's memory really goes: containers, the VM's claim, and what is in RAM. */
function DockerMemory({ d, onRelease }: { d: Snapshot["docker"]; onRelease: () => void }) {
  const used = d.containers_mem ?? 0;
  const idle = Math.max(d.vm_mem - used, 0);
  const big = (b: number) => {
    const [n, u] = mem(b).split(" ");
    return (
      <>
        {n}
        <small>{u}</small>
      </>
    );
  };
  if (d.status === "unresponsive") {
    return (
      <div className="pane strip">
        <div>
          <div className="big">{big(d.vm_mem)}</div>
          <div className="meta" style={{ color: "var(--alert)" }}>Docker's VM · engine not responding, list from {ago(d.checked)} ago</div>
        </div>
      </div>
    );
  }
  return (
    <div className="pane strip docker">
      <div>
        <div className="big">{big(used)}</div>
        <div className="meta">used by running containers</div>
      </div>
      <div title="What Activity Monitor shows for Docker">
        <div className="big">{big(d.vm_mem)}</div>
        <div className="meta">
          claimed by Docker's VM{d.vm_limit ? ` (limit ${mem(d.vm_limit)})` : ""}
          {d.vm_resident ? ` · ${mem(d.vm_resident)} in RAM now` : ""}
        </div>
      </div>
      <div className="docker-why">
        <div className="meta">
          {idle >= 2 ** 30
            ? `${mem(idle)} is mostly file cache Linux kept from earlier work. Docker holds it until it's cleared; macOS compresses or swaps it meanwhile.`
            : "Docker is holding about what its containers use."}
        </div>
        {idle >= 2 ** 30 ? (
          <button className="btn sm" onClick={onRelease}>
            Give it back
          </button>
        ) : null}
      </div>
    </div>
  );
}

function cap(s: string) {
  return s ? s[0].toUpperCase() + s.slice(1) : s;
}
