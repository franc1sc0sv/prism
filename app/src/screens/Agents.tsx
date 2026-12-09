import { useState } from "react";
import type { Screen } from "../App";
import { Bar, Icon, Kind, Load, SortHead, Status, sortBy, tint, useSort, useTick } from "../components/ui";
import { CATEGORY_TITLES, ago, cores, mem } from "../format";
import type { Snapshot } from "../types";

const COLS = "minmax(0, 1fr) 120px 64px 64px 92px";

export function Agents({ snap, go }: { snap: Snapshot; go: (s: Screen, q?: string) => void }) {
  useTick(30000);
  const [sort, by] = useSort<"name" | "host" | "open" | "cores" | "mem">("mem");
  const sessions = sortBy(snap.agents, sort, {
    name: (s) => (s.project ?? s.cwd?.split("/").pop() ?? "").toLowerCase(),
    host: (s) => s.host.toLowerCase(),
    open: (s) => -s.started,
    cores: (s) => s.cores,
    mem: (s) => s.mem,
  });
  // The biggest session starts open: its helpers are usually the story.
  const [open, setOpen] = useState<number | null>(sessions[0]?.pid ?? null);

  // Places are whatever launched each session: a terminal, an editor, a desktop app.
  const hosts = new Map<string, { n: number; mem: number; cores: number }>();
  for (const s of sessions) {
    const h = hosts.get(s.host) ?? { n: 0, mem: 0, cores: 0 };
    h.n += 1;
    h.mem += s.mem;
    h.cores += s.cores;
    hosts.set(s.host, h);
  }
  const totalMem = sessions.reduce((a, s) => a + s.mem, 0);
  const totalCores = sessions.reduce((a, s) => a + s.cores, 0);
  const maxMem = Math.max(...sessions.map((s) => s.mem), 1);
  const long = sessions.filter((s) => Date.now() / 1000 - s.started > 12 * 3600).length;
  const dupes = snap.findings.filter((f) => f.id.startsWith("duplicate-helper:"));
  const kinds = new Set(sessions.map((s) => s.label));

  if (sessions.length === 0) {
    return (
      <div className="page">
        <div className="top">
          <div className="title">AI agents</div>
          <span className="sp" />
          <Status ts={snap.ts} label="Watching" />
        </div>
        <div className="pane fill">
          <div className="empty">
            <div>
              <div className="strong">No AI agent sessions running</div>
              Claude Code, Codex, Gemini and Aider sessions show up here, from any terminal, editor or app.
            </div>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="page">
      <div className="top">
        <div className="title">AI agents</div>
        <span className="sp" />
        <Status ts={snap.ts} label={[...kinds].join(", ")} />
      </div>

      <div className="pane strip">
        <div>
          <div className="big">{sessions.length}</div>
          <div className="meta">sessions</div>
        </div>
        <div>
          <div className="big">{cores(totalCores)}<small>cores</small></div>
          <div className="meta">used together</div>
        </div>
        <div>
          <div className="big">{mem(totalMem).split(" ")[0]}<small>{mem(totalMem).split(" ")[1]}</small></div>
          <div className="meta">memory, with everything they started</div>
        </div>
        <div>
          <div className="big" style={long ? { color: "var(--alert)" } : undefined}>{long}</div>
          <div className="meta">open more than 12 h</div>
        </div>
      </div>

      <div className="grid fill" style={{ gridTemplateColumns: "minmax(0, 1.9fr) minmax(250px, 1fr)" }}>
        <div className="pane">
          <div className="tbl" style={{ ["--cols" as string]: COLS }}>
            <div className="th">
              <SortHead k="name" s={sort} by={by}>Session · project</SortHead>
              <SortHead k="host" s={sort} by={by}>Running in</SortHead>
              <SortHead k="open" s={sort} by={by} num>Open</SortHead>
              <SortHead k="cores" s={sort} by={by} num>CPU</SortHead>
              <SortHead k="mem" s={sort} by={by} num>Memory</SortHead>
            </div>
            <div className="scroll">
              {sessions.map((s) => {
                const kids = s.children.filter((c) => c.category !== "agent").sort((a, b) => b.count - a.count);
                const helpers = kids.reduce((a, k) => a + k.count, 0);
                const isOpen = open === s.pid;
                const name = s.project ?? s.cwd?.split("/").pop() ?? "Unknown folder";
                return (
                  <div key={s.pid}>
                    <div className={`tr click${isOpen ? " open" : ""}`} onClick={() => setOpen(isOpen ? null : s.pid)}>
                      <div className="cell">
                        <Icon name="chevron" className="chev" />
                        <Kind category="agent" />
                        <div style={{ minWidth: 0 }}>
                          <div className="t ellipsis">{name}</div>
                          <div className="meta ellipsis">
                            {kinds.size > 1 ? `${s.label} · ` : ""}
                            {helpers ? `${helpers} helper${helpers === 1 ? "" : "s"}` : "no helpers"}
                            {s.ports.length ? ` · ${s.ports.length} port${s.ports.length === 1 ? "" : "s"}` : ""}
                          </div>
                        </div>
                      </div>
                      <span className="meta ellipsis">{s.host}</span>
                      <span className="num meta">{ago(s.started)}</span>
                      <Load c={s.cores} />
                      <div className="val">
                        <span className="num">{mem(s.mem)}</span>
                        <Bar frac={s.mem / maxMem} />
                      </div>
                    </div>
                    {isOpen ? (
                      <>
                        {kids.map((k) => (
                          <div key={k.category + k.label} className="tr child click" onClick={() => go("processes", k.label)}>
                            <div className="cell" style={{ paddingLeft: 50 }}>
                              <span className="dot" style={{ background: tint(k.category, 0.9) }} />
                              <span className="ellipsis">{k.label}</span>
                              {k.count > 1 ? <span className="meta">×{k.count}</span> : null}
                            </div>
                            <span className="meta">{CATEGORY_TITLES[k.category]}</span>
                            <span />
                            <span />
                            <span />
                          </div>
                        ))}
                        {s.ports.length ? (
                          <div className="tr child">
                            <div className="cell" style={{ paddingLeft: 50 }}>
                              <span className="meta">Listening on</span>
                              {s.ports.map((p) => (
                                <span key={p} className="port">:{p}</span>
                              ))}
                            </div>
                          </div>
                        ) : null}
                        {s.cwd ? (
                          <div className="tr child">
                            <span className="mono dim ellipsis" style={{ paddingLeft: 50 }}>{s.cwd}</span>
                          </div>
                        ) : null}
                      </>
                    ) : null}
                  </div>
                );
              })}
            </div>
          </div>
        </div>

        <div style={{ display: "flex", flexDirection: "column", gap: 10, minHeight: 0 }}>
          <div className="pane">
            <div className="pane-h">
              <span className="pane-t">Where they run</span>
              <span className="sp" />
              <span className="pane-s">{hosts.size} place{hosts.size === 1 ? "" : "s"}</span>
            </div>
            <div style={{ paddingBottom: 10 }}>
              {[...hosts.entries()].sort((a, b) => b[1].mem - a[1].mem).map(([host, h]) => (
                <div key={host} className="mini">
                  <div style={{ minWidth: 0 }}>
                    <div className="ellipsis strong">{host}</div>
                    <div className="meta">{h.n} session{h.n === 1 ? "" : "s"} · {cores(h.cores)} cores</div>
                  </div>
                  <Bar frac={h.mem / totalMem} />
                  <span className="num strong">{mem(h.mem)}</span>
                </div>
              ))}
            </div>
          </div>

          <div className="pane fill">
            <div className="pane-h">
              <span className="pane-t">Started once per session</span>
              <span className="sp" />
              <span className="pane-s">{dupes.length || "none"}</span>
            </div>
            {dupes.length === 0 ? (
              <div className="empty">No helper is running once per session.</div>
            ) : (
              <div className="scroll" style={{ paddingBottom: 6 }}>
                {dupes.map((f) => (
                  <div key={f.id} className="find" style={{ gridTemplateColumns: "40px 1fr" }}>
                    <span className="n">{f.value}</span>
                    <span className="x">{f.text}</span>
                  </div>
                ))}
                <div className="meta" style={{ padding: "6px 12px 4px", lineHeight: 1.45 }}>
                  Each session starts its own copy of these helpers (usually MCP servers). One shared copy would use less memory.
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
