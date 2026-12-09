import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "./api";
import { Icon } from "./components/ui";
import { mem } from "./format";
import type { Snapshot } from "./types";
import { Overview } from "./screens/Overview";
import { Processes } from "./screens/Processes";
import { Services } from "./screens/Services";
import { Agents } from "./screens/Agents";
import { History } from "./screens/History";
import { Ports } from "./screens/Ports";
import { Sessions } from "./screens/Sessions";
import { Report } from "./screens/Report";

export type Screen = "overview" | "processes" | "services" | "ports" | "agents" | "sessions" | "history" | "report";

/** Recent samples for the sparklines on the overview. */
export interface Series {
  t: number[];
  cpu: number[];
  mem: number[];
  rx: number[];
  tx: number[];
}

const KEEP = 150; // ~5 min at the visible 2 s cadence

const SCREENS: { id: Screen; title: string }[] = [
  { id: "overview", title: "Overview" },
  { id: "processes", title: "Processes" },
  { id: "services", title: "Services" },
  { id: "ports", title: "Ports" },
  { id: "agents", title: "AI agents" },
  { id: "sessions", title: "Sessions" },
  { id: "history", title: "History" },
  { id: "report", title: "Report" },
];

export function App() {
  const initial = window.location.hash.slice(1).split("?")[0] as Screen;
  const [screen, setScreen] = useState<Screen>(SCREENS.some((s) => s.id === initial) ? initial : "overview");
  const [query, setQuery] = useState(decodeURIComponent(window.location.hash.split("?")[1] ?? ""));
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const series = useRef<Series>({ t: [], cpu: [], mem: [], rx: [], tx: [] });

  // Follow links that change the hash while the app is open (#screen?query).
  useEffect(() => {
    const follow = () => {
      const [id, q] = window.location.hash.slice(1).split("?");
      if (!SCREENS.some((s) => s.id === id)) return;
      setScreen(id as Screen);
      setQuery(decodeURIComponent(q ?? ""));
    };
    window.addEventListener("hashchange", follow);
    return () => window.removeEventListener("hashchange", follow);
  }, []);

  const push = (t: number, cpu: number, m: number, rx: number, tx: number) => {
    const s = series.current;
    if (s.t.length && t <= s.t[s.t.length - 1]) return;
    s.t.push(t);
    s.cpu.push(cpu);
    s.mem.push(m);
    s.rx.push(rx);
    s.tx.push(tx);
    for (const k of ["t", "cpu", "mem", "rx", "tx"] as const) if (s[k].length > KEEP) s[k].splice(0, s[k].length - KEEP);
  };

  const refresh = useCallback(async () => {
    try {
      const s = await api.snapshot();
      push(s.ts, s.cpu.busy, s.memory.used, s.net.rx_rate, s.net.tx_rate);
      setSnap(s);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  // Seed the sparklines from the daemon's history so they are full on open.
  useEffect(() => {
    api
      .history(Math.floor(Date.now() / 1000) - 600)
      .then((pts) => pts.forEach((p) => push(p.t, p.cpu, p.mem, p.rx, p.tx)))
      .catch(() => {});
  }, []);

  // Poll only while the window is visible; the daemon samples faster while we do.
  useEffect(() => {
    let timer: number | undefined;
    const tick = async () => {
      if (document.visibilityState === "visible") {
        api.visible().catch(() => {});
        await refresh();
      }
      timer = window.setTimeout(tick, 2000);
    };
    tick();
    return () => window.clearTimeout(timer);
  }, [refresh]);

  const go = (s: Screen, q = "") => {
    setScreen(s);
    setQuery(q);
    window.history.replaceState(null, "", `#${s}`);
  };
  const alerts = snap?.findings.filter((f) => f.level === "high").length ?? 0;

  return (
    <div className="shell">
      <div className="drag" data-tauri-drag-region />
      <nav className="rail">
        {SCREENS.map((s) => (
          <button key={s.id} className={`nav${screen === s.id ? " on" : ""}`} onClick={() => go(s.id)} aria-label={s.title}>
            <Icon name={s.id} />
            {s.id === "overview" && alerts > 0 ? <span className="badge" /> : null}
            <span className="tip">{s.title}</span>
          </button>
        ))}
        <span className="spacer" />
        {snap ? (
          <div className="own" title="What Prism itself costs">
            {snap.own.cores.toFixed(3)}
            <br />
            {mem(snap.own.mem)}
          </div>
        ) : null}
      </nav>
      <main className="main">
        {snap && error ? (
          <div className="offline" role="status">
            <span className="dot alert" />
            Prism's background service isn't answering. Showing what it saw at{" "}
            {new Date(snap.ts * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" })}; retrying…
          </div>
        ) : null}
        {!snap ? (
          <div className="page">
            <div className="empty">
              {error ? (
                <div>
                  <div className="strong">Can't reach Prism's background service</div>
                  <div>{error}</div>
                </div>
              ) : (
                "Reading your Mac…"
              )}
            </div>
          </div>
        ) : screen === "overview" ? (
          <Overview snap={snap} series={series.current} go={go} />
        ) : screen === "processes" ? (
          <Processes snap={snap} initialQuery={query} onChanged={refresh} />
        ) : screen === "services" ? (
          <Services snap={snap} onChanged={refresh} />
        ) : screen === "ports" ? (
          <Ports snap={snap} go={go} onChanged={refresh} />
        ) : screen === "agents" ? (
          <Agents snap={snap} go={go} />
        ) : screen === "sessions" ? (
          <Sessions key={query} snap={snap} initial={query} />
        ) : screen === "report" ? (
          <Report onChanged={refresh} />
        ) : (
          <History snap={snap} />
        )}
      </main>
    </div>
  );
}
