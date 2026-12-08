import { useCallback, useEffect, useState } from "react";
import { api } from "./api";
import { Icon } from "./components/ui";
import type { Snapshot } from "./types";
import { Overview } from "./screens/Overview";
import { Processes } from "./screens/Processes";
import { Services } from "./screens/Services";
import { Agents } from "./screens/Agents";
import { History } from "./screens/History";

export type Screen = "overview" | "processes" | "services" | "agents" | "history";

const SCREENS: { id: Screen; title: string }[] = [
  { id: "overview", title: "Overview" },
  { id: "processes", title: "Processes" },
  { id: "services", title: "Services" },
  { id: "agents", title: "AI agents" },
  { id: "history", title: "History" },
];

export function App() {
  const initial = window.location.hash.slice(1) as Screen;
  const [screen, setScreen] = useState<Screen>(SCREENS.some((s) => s.id === initial) ? initial : "overview");
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setSnap(await api.snapshot());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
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

  const go = (s: Screen) => {
    setScreen(s);
    window.history.replaceState(null, "", `#${s}`);
  };
  const alerts = snap?.findings.filter((f) => f.level === "high").length ?? 0;

  return (
    <div className="shell">
      <div className="drag" data-tauri-drag-region />
      <nav className="rail">
        {SCREENS.map((s) => (
          <button key={s.id} className={`ic${screen === s.id ? " on" : ""}`} onClick={() => go(s.id)} aria-label={s.title}>
            <Icon name={s.id} />
            {s.id === "overview" && alerts > 0 ? <span className="badge" /> : null}
            <span className="tip">{s.title}</span>
          </button>
        ))}
      </nav>
      <main className="main">
        {!snap ? (
          <div className="empty" style={{ marginTop: 120 }}>
            {error ? (
              <>
                <div className="tb" style={{ color: "#fff", marginBottom: 6 }}>Can't reach the Prism daemon</div>
                <div>{error}</div>
              </>
            ) : (
              "Reading your Mac…"
            )}
          </div>
        ) : screen === "overview" ? (
          <Overview snap={snap} go={go} onChanged={refresh} />
        ) : screen === "processes" ? (
          <Processes snap={snap} onChanged={refresh} />
        ) : screen === "services" ? (
          <Services snap={snap} onChanged={refresh} />
        ) : screen === "agents" ? (
          <Agents snap={snap} />
        ) : (
          <History snap={snap} />
        )}
      </main>
    </div>
  );
}
