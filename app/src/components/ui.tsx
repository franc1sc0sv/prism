import { useState, type ReactNode } from "react";
import { api } from "../api";
import type { ActionPreview } from "../types";

const PATHS: Record<string, ReactNode> = {
  overview: (
    <>
      <rect x="3" y="3" width="7" height="7" rx="2" />
      <rect x="14" y="3" width="7" height="7" rx="2" />
      <rect x="3" y="14" width="7" height="7" rx="2" />
      <rect x="14" y="14" width="7" height="7" rx="2" />
    </>
  ),
  processes: (
    <>
      <path d="M9 6h12M9 12h12M9 18h12" />
      <circle cx="4.5" cy="6" r="1" />
      <circle cx="4.5" cy="12" r="1" />
      <circle cx="4.5" cy="18" r="1" />
    </>
  ),
  services: (
    <>
      <path d="M21 8l-9-5-9 5 9 5 9-5z" />
      <path d="M3 8v8l9 5 9-5V8" />
      <path d="M12 13v8" />
    </>
  ),
  agents: (
    <>
      <path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z" />
      <path d="M19 16l.7 1.8 1.8.7-1.8.7L19 21l-.7-1.8-1.8-.7 1.8-.7z" />
    </>
  ),
  disk: (
    <>
      <path d="M21 12A9 9 0 1 1 12 3v9z" />
      <path d="M15 3.6A9 9 0 0 1 20.4 9H15z" />
    </>
  ),
  history: (
    <>
      <path d="M3 3v18h18" />
      <path d="M7 15l4-4 3 3 5-6" />
    </>
  ),
  container: (
    <>
      <rect x="3" y="7" width="18" height="13" rx="2" />
      <path d="M8 7V4h8v3" />
    </>
  ),
  app: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="3" />
      <path d="M3 9h18" />
    </>
  ),
  tool: <path d="M14.7 6.3a4 4 0 0 0-5.4 5.4L3 18l3 3 6.3-6.3a4 4 0 0 0 5.4-5.4l-2.5 2.5-2.4-.6-.6-2.4z" />,
  gear: (
    <>
      <circle cx="12" cy="12" r="3" />
      <path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z" />
    </>
  ),
  system: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M12 7v5l3 2" />
    </>
  ),
  vm: (
    <>
      <rect x="2" y="4" width="20" height="13" rx="2" />
      <path d="M8 21h8M12 17v4" />
    </>
  ),
  question: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M9.5 9a2.5 2.5 0 1 1 3.5 2.3c-.7.3-1 .9-1 1.7M12 17h.01" />
    </>
  ),
};

export function Icon({ name }: { name: string }) {
  return <svg viewBox="0 0 24 24">{PATHS[name] ?? PATHS.question}</svg>;
}

export const CATEGORY_ICON: Record<string, string> = {
  agent: "agents",
  vm: "vm",
  app: "app",
  service: "services",
  devtool: "tool",
  background: "gear",
  system: "system",
  unclassified: "question",
};

export function Track({ frac, hot }: { frac: number; hot?: boolean }) {
  const w = `${Math.max(0, Math.min(1, frac)) * 100}%`;
  return (
    <div className="track">
      <b className={hot ? "hot" : undefined} style={{ width: w }} />
    </div>
  );
}

export function Live({ ts, label }: { ts: number; label: string }) {
  const stale = "__TAURI_INTERNALS__" in window && ts > 0 && Date.now() / 1000 - ts > 20;
  return (
    <div className={`live${stale ? " stale" : ""}`}>
      <i />
      {stale ? "Waiting for data…" : label}
    </div>
  );
}

/** Two-step action: preview what would happen, then confirm. */
export function useAction(onDone?: () => void) {
  const [sheet, setSheet] = useState<{ params: Record<string, unknown>; title: string; preview: ActionPreview } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function ask(title: string, params: Record<string, unknown>) {
    setError(null);
    try {
      const preview = await api.act(params);
      setSheet({ params, title, preview });
    } catch (e) {
      setError(String(e));
    }
  }

  async function confirm() {
    if (!sheet) return;
    setBusy(true);
    try {
      const result = await api.act({ ...sheet.params, confirm: true });
      setSheet({ ...sheet, preview: result });
      onDone?.();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const element = sheet ? (
    <div className="scrim" onClick={() => !busy && setSheet(null)}>
      <div className="sheet" onClick={(e) => e.stopPropagation()}>
        <div className="tb" style={{ fontSize: 16 }}>{sheet.title}</div>
        {sheet.preview.results ? (
          <>
            <div className="m" style={{ marginTop: 6 }}>
              Done. {sheet.preview.results.filter((r) => r.ok).length} of {sheet.preview.results.length} succeeded.
            </div>
            <div className="items">
              {sheet.preview.results.map((r) => (
                <div key={r.id}>
                  {r.ok ? "✓" : "✕"} {r.label}
                  {r.error ? <span className="m"> — {r.error}</span> : null}
                </div>
              ))}
            </div>
            <div className="row">
              <span className="sp" />
              <button className="btn" onClick={() => setSheet(null)}>Close</button>
            </div>
          </>
        ) : (
          <>
            <div className="m" style={{ marginTop: 6 }}>
              This will affect {sheet.preview.preview?.length ?? 0} item{(sheet.preview.preview?.length ?? 0) === 1 ? "" : "s"}:
            </div>
            <div className="items">
              {sheet.preview.preview?.map((p) => <div key={p.id}>{p.label}</div>)}
            </div>
            <div className="row">
              <span className="m">Processes get a polite stop first. Files go to the Trash.</span>
              <span className="sp" />
              <button className="btn ghost" disabled={busy} onClick={() => setSheet(null)}>Cancel</button>
              <button className="btn danger" disabled={busy} onClick={confirm}>{busy ? "Working…" : "Confirm"}</button>
            </div>
          </>
        )}
        {error ? <div className="tag" style={{ marginTop: 10 }}>{error}</div> : null}
      </div>
    </div>
  ) : error ? (
    <div className="scrim" onClick={() => setError(null)}>
      <div className="sheet">
        <div className="tb">Can't do that</div>
        <div className="m" style={{ marginTop: 8 }}>{error}</div>
      </div>
    </div>
  ) : null;

  return { ask, element };
}

export function Sparkline({ values, height = 60, max }: { values: number[]; height?: number; max?: number }) {
  if (values.length < 2) return <div className="empty" style={{ padding: 12 }}>Collecting…</div>;
  const hi = max ?? Math.max(...values, 0.0001);
  const w = 400;
  const pts = values.map((v, i) => `${(i / (values.length - 1)) * w},${height - (v / hi) * (height - 4) - 2}`);
  return (
    <svg className="spark" viewBox={`0 0 ${w} ${height}`} preserveAspectRatio="none" style={{ height }}>
      <defs>
        <linearGradient id="sg" x1="0" x2="0" y1="0" y2="1">
          <stop offset="0" stopColor="#c4b5fd" stopOpacity="0.45" />
          <stop offset="1" stopColor="#c4b5fd" stopOpacity="0" />
        </linearGradient>
      </defs>
      <path d={`M0,${height} L${pts.join(" L")} L${w},${height} Z`} fill="url(#sg)" />
      <polyline points={pts.join(" ")} fill="none" stroke="#ede9fe" strokeWidth="1.6" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}
