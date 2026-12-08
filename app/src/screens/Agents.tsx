import { Live } from "../components/ui";
import { ago, cores, initials, mem } from "../format";
import type { Snapshot } from "../types";

export function Agents({ snap }: { snap: Snapshot }) {
  const sessions = snap.agents;
  // Hosts are whatever launched each session: a terminal, an editor, a desktop app.
  const hosts = new Map<string, number>();
  for (const s of sessions) hosts.set(s.host, (hosts.get(s.host) ?? 0) + 1);
  const kinds = new Set(sessions.map((s) => s.label));
  const dupes = snap.findings.filter((f) => f.id.startsWith("duplicate-helper:"));

  return (
    <>
      <div className="head">
        <div className="h1">AI agents</div>
        <Live ts={snap.ts} label={`${sessions.length} session${sessions.length === 1 ? "" : "s"} · ${hosts.size} place${hosts.size === 1 ? "" : "s"}`} />
      </div>

      {sessions.length === 0 ? (
        <div className="g empty">No AI agent sessions are running right now.</div>
      ) : (
        <>
          <div className="grid4">
            {[...hosts.entries()].map(([host, n], i) => (
              <div key={host} className={`g${i === 0 ? " gp" : ""}`} style={{ padding: 14 }}>
                <div className="ico" style={{ marginBottom: 12 }}>{initials(host)}</div>
                <div className="tb ellipsis">{host}</div>
                <div className="m">{n} session{n === 1 ? "" : "s"}</div>
              </div>
            ))}
          </div>

          <div className="r head-row m" style={{ paddingTop: 16 }}>
            <span>Sessions{kinds.size > 1 ? ` · ${[...kinds].join(", ")}` : ""}</span>
            <span>Cores</span>
            <span>Memory</span>
          </div>
          <div className="g" style={{ padding: "4px 16px 6px" }}>
            <div className="list">
              {sessions.map((s) => {
                const kids = s.children.filter((c) => c.category !== "agent");
                const longRunning = Date.now() / 1000 - s.started > 12 * 3600;
                return (
                  <div key={s.pid} className="r">
                    <div style={{ minWidth: 0 }}>
                      <div className="row" style={{ gap: 8 }}>
                        <span className="tb ellipsis">{s.project ?? s.cwd?.split("/").pop() ?? "Unknown folder"}</span>
                        <span className="m ellipsis">
                          {kinds.size > 1 ? `${s.label} · ` : ""}
                          {s.host} · {ago(s.started)}
                        </span>
                        {longRunning ? <span className="tag">Long-running</span> : null}
                      </div>
                      {kids.length || s.ports.length ? (
                        <div className="row" style={{ gap: 5, marginTop: 7, flexWrap: "wrap" }}>
                          {kids.slice(0, 5).map((k) => (
                            <span key={k.category + k.label} className="tag w">
                              {k.label}
                              {k.count > 1 ? ` ×${k.count}` : ""}
                            </span>
                          ))}
                          {s.ports.slice(0, 3).map((p) => (
                            <span key={p} className="port">:{p}</span>
                          ))}
                        </div>
                      ) : null}
                    </div>
                    <span className="v">{cores(s.cores)}</span>
                    <span className="v">{mem(s.mem)}</span>
                  </div>
                );
              })}
            </div>
          </div>

          {dupes.map((f) => (
            <div key={f.id} className="g gp row" style={{ marginTop: 12, padding: "14px 18px" }}>
              <span className="num" style={{ fontSize: 22 }}>{f.value}</span>
              <span className="m" style={{ color: "rgba(255,255,255,.85)" }}>{f.text}</span>
            </div>
          ))}
        </>
      )}
    </>
  );
}
