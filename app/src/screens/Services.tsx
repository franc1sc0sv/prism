import { useState } from "react";
import { Icon, Kind, Status, useAction } from "../components/ui";
import { KIND_TITLES, ago, cores, mem } from "../format";
import type { Container, LocalService, ServiceGroup, Snapshot } from "../types";

const COLS = "minmax(0, 1fr) 140px 210px 56px 56px 72px 84px";

export function Services({ snap, onChanged }: { snap: Snapshot; onChanged: () => void }) {
  const [kind, setKind] = useState<string>("all");
  const [open, setOpen] = useState<Set<string>>(() => new Set(snap.services.slice(0, 2).map((s) => s.key)));
  const action = useAction(onChanged);
  const d = snap.docker;

  const containers = new Map(d.containers.map((c) => [c.id, c]));
  const local = new Map(snap.local_services.map((l) => [l.pid, l]));
  const running = d.containers.filter((c) => c.state === "running").length + snap.local_services.length;
  const stopped = d.containers.filter((c) => c.state !== "running").length;
  const leftovers = d.containers.filter(isLeftover).length;
  const unhealthy = d.containers.filter((c) => c.health === "unhealthy").length;

  const kinds = new Map<string, number>();
  for (const s of snap.services) kinds.set(s.kind, (kinds.get(s.kind) ?? 0) + s.running + s.stopped);
  const list = snap.services.filter((s) => kind === "all" || s.kind === kind);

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
          <div className="big">{stopped}</div>
          <div className="meta">stopped</div>
        </div>
        <div>
          <div className="big" style={leftovers ? { color: "var(--alert)" } : undefined}>{leftovers}</div>
          <div className="meta">left over from tests</div>
        </div>
        <div>
          <div className="big" style={unhealthy ? { color: "var(--alert)" } : undefined}>{unhealthy}</div>
          <div className="meta">unhealthy</div>
        </div>
        {d.status !== "absent" ? (
          <div style={{ flex: 1 }}>
            <div className="big">
              {cores(d.vm_cores)}
              <small>cores</small>
              <span style={{ marginLeft: 14 }}>{mem(d.vm_mem).split(" ")[0]}</span>
              <small>{mem(d.vm_mem).split(" ")[1]}</small>
            </div>
            <div className="meta" style={d.status === "unresponsive" ? { color: "var(--alert)" } : undefined}>
              {d.status === "unresponsive"
                ? `Docker's VM · engine not responding, list from ${ago(d.checked)} ago`
                : "held by Docker's VM, whatever its containers use"}
            </div>
          </div>
        ) : null}
      </div>

      <div className="chips">
        <button className={`chip${kind === "all" ? " on" : ""}`} onClick={() => setKind("all")}>All<b>{running + stopped}</b></button>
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
              <span>{list.length} services</span>
              <span>Where</span>
              <span>Status</span>
              <span className="num">Age</span>
              <span className="num">CPU</span>
              <span className="num">Memory</span>
              <span />
            </div>
            <div className="scroll">
              {list.map((s) => (
                <Group
                  key={s.key}
                  s={s}
                  open={open.has(s.key)}
                  toggle={() => toggle(s.key)}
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
}: {
  s: ServiceGroup;
  open: boolean;
  toggle: () => void;
  locals: LocalService[];
  ctrs: Container[];
  onStop: (l: LocalService) => void;
  onRemove: (c: Container) => void;
}) {
  const where = [ctrs.length ? `Docker ${ctrs.length}` : null, locals.length ? `Local ${locals.length}` : null].filter(Boolean).join(" · ");
  // Running first, then newest.
  const sorted = [...ctrs].sort((a, b) => Number(b.state === "running") - Number(a.state === "running") || b.created - a.created);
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
            {s.running} running{s.stopped ? ` · ${s.stopped} stopped` : ""}
          </span>
          {s.leftovers ? <span className="tag alert">{s.leftovers} leftover</span> : null}
        </div>
        <span />
        <span className="num">{s.cores ? cores(s.cores) : "—"}</span>
        <span className="num">{s.mem ? mem(s.mem) : "—"}</span>
        <span />
      </div>
      {open
        ? [
            ...locals.map((l) => (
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
                <span className="num">{cores(l.cores)}</span>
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
      <span className="num">{c.cores !== null ? cores(c.cores) : <span className="dim">—</span>}</span>
      <span className="num">{c.mem !== null ? mem(c.mem) : <span className="dim">—</span>}</span>
      <div className="act">
        <button className="btn glass sm" onClick={onRemove}>Remove</button>
      </div>
    </div>
  );
}

function cap(s: string) {
  return s ? s[0].toUpperCase() + s.slice(1) : s;
}

/** Same rule as the core: test-tool label, or a random name with no Compose project. */
function isLeftover(c: Container): boolean {
  if (Object.keys(c.labels).some((k) => k.startsWith("org.testcontainers"))) return true;
  const parts = c.name.split("_");
  return !c.compose_project && parts.length === 2 && parts.every((p) => /^[a-z]+$/.test(p));
}
