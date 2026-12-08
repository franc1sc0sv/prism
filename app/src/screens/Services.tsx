import { useState } from "react";
import { Live, useAction } from "../components/ui";
import { KIND_TITLES, ago, cores, initials, mem } from "../format";
import type { Container, Snapshot } from "../types";

export function Services({ snap, onChanged }: { snap: Snapshot; onChanged: () => void }) {
  const [kind, setKind] = useState<string>("all");
  const [open, setOpen] = useState<string | null>(snap.services[0]?.key ?? null);
  const action = useAction(onChanged);
  const d = snap.docker;

  const containers = new Map(d.containers.map((c) => [c.id, c]));
  const local = new Map(snap.local_services.map((l) => [l.pid, l]));
  const running = d.containers.filter((c) => c.state === "running").length + snap.local_services.length;
  const stopped = d.containers.filter((c) => c.state !== "running").length;
  const leftovers = d.containers.filter(isLeftover).length;

  const kinds = new Map<string, number>();
  for (const s of snap.services) kinds.set(s.kind, (kinds.get(s.kind) ?? 0) + s.running + s.stopped);
  const list = snap.services.filter((s) => kind === "all" || s.kind === kind);

  const where = d.status === "ok" ? "Docker + local" : d.status === "unresponsive" ? "Docker is not responding" : "Local only";

  return (
    <>
      <div className="head">
        <div className="h1">Services</div>
        <Live ts={snap.ts} label={where} />
      </div>

      {d.status === "unresponsive" ? (
        <div className="g gp row" style={{ marginBottom: 12 }}>
          <span className="dot" style={{ background: "var(--alert)", boxShadow: "0 0 8px var(--alert)" }} />
          <span className="m" style={{ color: "rgba(255,255,255,.85)" }}>
            The Docker engine stopped answering. Its VM is still using {cores(d.vm_cores)} cores and {mem(d.vm_mem)}. The list
            below is from {ago(d.checked)} ago.
          </span>
        </div>
      ) : null}

      <div className="g gp row" style={{ padding: "18px 20px", gap: 26 }}>
        <Stat n={running} label="running" />
        <Stat n={stopped} label="stopped" />
        {leftovers > 0 ? <Stat n={leftovers} label="leftovers" /> : null}
        {d.status !== "absent" ? (
          <>
            <div className="divider" />
            <div>
              <div className="num" style={{ fontSize: 22 }}>
                {cores(d.vm_cores)}
                <small>cores</small>
              </div>
              <div className="m">{mem(d.vm_mem)} held by Docker</div>
            </div>
          </>
        ) : null}
        <span className="sp" />
        {leftovers > 0 ? (
          <button className="btn" onClick={() => action.ask("Remove leftover containers", { action: "leftover-containers" })}>
            Clean up {leftovers}
          </button>
        ) : null}
      </div>

      <div className="chips" style={{ margin: "14px 0" }}>
        <button className={`chip${kind === "all" ? " on" : ""}`} onClick={() => setKind("all")}>All</button>
        {[...kinds.entries()].map(([k, n]) => (
          <button key={k} className={`chip${kind === k ? " on" : ""}`} onClick={() => setKind(k)}>
            {KIND_TITLES[k] ?? k}
            <b>{n}</b>
          </button>
        ))}
      </div>

      {list.length === 0 ? (
        <div className="g empty">No services found. Databases, containers and local servers will show up here.</div>
      ) : (
        <div className="g" style={{ padding: "4px 16px 6px" }}>
          <div className="list">
            {list.map((s) => {
              const isOpen = open === s.key;
              const where = [s.containers.length ? `${s.containers.length} in Docker` : null, s.local.length ? `${s.local.length} local` : null]
                .filter(Boolean)
                .join(" · ");
              const flags = [s.unhealthy ? `${s.unhealthy} unhealthy` : null, s.leftovers ? `${s.leftovers} leftover` : null].filter(Boolean);
              return (
                <div key={s.key} style={{ display: "contents" }}>
                  <div className={`r clickable${isOpen ? " sel" : ""}`} onClick={() => setOpen(isOpen ? null : s.key)}>
                    <div className="row">
                      <span className="ico">{initials(s.name)}</span>
                      <div style={{ minWidth: 0 }}>
                        <div className="row" style={{ gap: 8 }}>
                          <span className="tb ellipsis">{s.name}</span>
                          {flags.map((f) => (
                            <span key={f} className="tag">{f}</span>
                          ))}
                        </div>
                        <div className="m">{where}{s.stopped ? ` · ${s.stopped} stopped` : ""}</div>
                      </div>
                    </div>
                    <span className="v">{s.cores ? cores(s.cores) : "—"}</span>
                    <span className="v">{s.mem ? mem(s.mem) : "—"}</span>
                  </div>
                  {isOpen
                    ? [
                        ...s.local.map((pid) => local.get(pid)).filter(Boolean).map((l) => (
                          <div key={`l${l!.pid}`} className="r ind">
                            <div className="row">
                              <span className="t ellipsis">{l!.label}</span>
                              {l!.ports.slice(0, 3).map((p) => (
                                <span key={p} className="port">:{p}</span>
                              ))}
                              <span className="tag w">{l!.started_by}</span>
                              <span className="sp" />
                              <button className="btn ghost small" onClick={() => action.ask(`Stop ${l!.label}`, { action: "kill", pid: l!.pid })}>
                                Stop
                              </button>
                            </div>
                            <span className="v">{cores(l!.cores)}</span>
                            <span className="m">{mem(l!.mem)}</span>
                          </div>
                        )),
                        ...s.containers.map((id) => containers.get(id)).filter(Boolean).map((c) => (
                          <ContainerRow key={c!.id} c={c!} onRemove={() => action.ask(`Remove ${c!.name}`, { action: "remove-container", id: c!.id })} />
                        )),
                      ]
                    : null}
                </div>
              );
            })}
          </div>
        </div>
      )}
      {action.element}
    </>
  );
}

function ContainerRow({ c, onRemove }: { c: Container; onRemove: () => void }) {
  const running = c.state === "running";
  return (
    <div className="r ind">
      <div className="row">
        <span className="dot" style={{ background: running ? "#fff" : "rgba(255,255,255,.25)", boxShadow: running ? "0 0 6px #fff" : "none" }} />
        <span className="t ellipsis" style={{ color: running ? undefined : "var(--ink-3)" }} title={c.image}>{c.name}</span>
        {c.ports.slice(0, 2).map((p) => (
          <span key={p.host_port} className="port">:{p.host_port}</span>
        ))}
        {c.health === "unhealthy" ? <span className="tag">Unhealthy</span> : null}
        {isLeftover(c) ? <span className="tag">Leftover</span> : c.compose_project ? <span className="tag w">{c.compose_project}</span> : null}
        {!running ? <span className="tag w">Stopped</span> : null}
        <span className="sp" />
        <button className="btn ghost small" onClick={onRemove}>Remove</button>
      </div>
      <span className="v">{c.cores !== null ? cores(c.cores) : "—"}</span>
      <span className="m">{c.mem !== null ? mem(c.mem) : ago(c.created)}</span>
    </div>
  );
}

function Stat({ n, label }: { n: number; label: string }) {
  return (
    <div>
      <div className="num">{n}</div>
      <div className="m">{label}</div>
    </div>
  );
}

/** Same rule as the core: test-tool label, or a random name with no Compose project. */
function isLeftover(c: Container): boolean {
  if (Object.keys(c.labels).some((k) => k.startsWith("org.testcontainers"))) return true;
  const parts = c.name.split("_");
  return !c.compose_project && parts.length === 2 && parts.every((p) => /^[a-z]+$/.test(p));
}
