import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { api } from "../api";
import { load } from "../format";
import type { ActionPreview, Category } from "../types";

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
  report: (
    <>
      <path d="M4 20V10M10 20V4M16 20v-7M22 20H2" />
    </>
  ),
  sessions: (
    <>
      <path d="M3 6h7M14 6h7M3 12h3M10 12h11M3 18h11M18 18h3" />
      <circle cx="12" cy="6" r="1.6" />
      <circle cx="8" cy="12" r="1.6" />
      <circle cx="16" cy="18" r="1.6" />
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
  ports: (
    <>
      <path d="M5 12h3M16 12h3" />
      <rect x="8" y="8" width="8" height="8" rx="1.5" />
      <path d="M10 8V5M14 8V5M10 19v-3M14 19v-3" />
    </>
  ),
  search: (
    <>
      <circle cx="11" cy="11" r="7" />
      <path d="M20 20l-3.5-3.5" />
    </>
  ),
  chevron: <path d="M9 6l6 6-6 6" />,
  question: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M9.5 9a2.5 2.5 0 1 1 3.5 2.3c-.7.3-1 .9-1 1.7M12 17h.01" />
    </>
  ),
};

export function Icon({ name, className }: { name: string; className?: string }) {
  return (
    <svg viewBox="0 0 24 24" className={`i${className ? ` ${className}` : ""}`}>
      {PATHS[name] ?? PATHS.question}
    </svg>
  );
}

export const CATEGORY_ICON: Record<string, string> = {
  agent: "agents",
  vm: "vm",
  app: "app",
  service: "container",
  devtool: "tool",
  background: "gear",
  system: "system",
  unclassified: "question",
};

/** RGB triple for a category, from the CSS tokens (--k-app etc.). */
export function tint(category: Category | string, alpha: number): string {
  return `rgba(var(--k-${category}, 190, 196, 214), ${alpha})`;
}

/** A small glass tile with the category's icon and tint. */
export function Kind({ category }: { category: Category | string }) {
  return (
    <span className="kind" style={{ background: tint(category, 0.2), boxShadow: `inset 0 0 0 0.5px ${tint(category, 0.45)}` }}>
      <Icon name={CATEGORY_ICON[category] ?? "question"} />
    </span>
  );
}

export function Bar({ frac, alert }: { frac: number; alert?: boolean }) {
  return (
    <div className={`bar${alert ? " alert" : ""}`}>
      <b style={{ width: `${Math.max(0, Math.min(1, frac)) * 100}%` }} />
    </div>
  );
}

export function Status({ ts, label }: { ts: number; label: string }) {
  const stale = "__TAURI_INTERNALS__" in window && ts > 0 && Date.now() / 1000 - ts > 20;
  return (
    <div className={`status${stale ? " stale" : ""}`}>
      <i />
      {stale ? "Waiting for data…" : label}
    </div>
  );
}

export function Seg<T extends string>({ value, options, onChange }: { value: T; options: { id: T; label: string }[]; onChange: (v: T) => void }) {
  return (
    <div className="seg">
      {options.map((o) => (
        <button key={o.id} className={value === o.id ? "on" : undefined} onClick={() => onChange(o.id)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Search({ value, onChange, placeholder }: { value: string; onChange: (v: string) => void; placeholder: string }) {
  return (
    <label className="search">
      <Icon name="search" />
      <input value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder} spellCheck={false} />
    </label>
  );
}

/** Measures an element; charts and the treemap draw at real pixel size. */
export function useSize<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    // Measure now so the first paint has the real size; the observer keeps it current.
    const r = el.getBoundingClientRect();
    setSize({ w: r.width, h: r.height });
    const ro = new ResizeObserver(([e]) => setSize({ w: e.contentRect.width, h: e.contentRect.height }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, size] as const;
}

/** Two-step action: preview what would happen, then confirm. */
export function useAction(onDone?: () => void) {
  const [sheet, setSheet] = useState<{ params: Record<string, unknown>; title: string; preview: ActionPreview } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function ask(title: string, params: Record<string, unknown>) {
    setError(null);
    try {
      setSheet({ params, title, preview: await api.act(params) });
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

  const close = () => !busy && (setSheet(null), setError(null));
  const items = sheet?.preview.preview ?? [];
  const engine = items.some((p) => p.kind === "engine") || !!sheet?.preview.results?.some((r) => r.id === "docker-cache");
  const element =
    sheet || error ? (
      <div className="scrim" onClick={close}>
        <div className="sheet" onClick={(e) => e.stopPropagation()}>
          {!sheet ? (
            <>
              <h3>That didn't work</h3>
              <div className="meta">{error}</div>
              <div className="foot"><span className="sp" /><button className="btn" onClick={close}>Close</button></div>
            </>
          ) : sheet.preview.results ? (
            <>
              <h3>{sheet.title}</h3>
              <div className="meta">
                {engine
                  ? sheet.preview.results.every((r) => r.ok)
                    ? "Docker's VM let go of its file cache. The memory goes back to macOS over the next few seconds."
                    : "Docker's VM could not clear its file cache."
                  : `Done: ${sheet.preview.results.filter((r) => r.ok).length} of ${sheet.preview.results.length} succeeded.`}
              </div>
              <div className="items">
                {sheet.preview.results.map((r) => (
                  <div key={r.id}>
                    {r.ok ? "✓" : "✕"} {r.label}
                    {r.error ? <span className="dim"> · {r.error}</span> : null}
                  </div>
                ))}
              </div>
              <div className="foot"><span className="sp" /><button className="btn" onClick={close}>Done</button></div>
            </>
          ) : (
            <>
              <h3>{sheet.title}</h3>
              {items.length === 0 ? (
                <div className="meta">Nothing to do right now.</div>
              ) : (
                <>
                  <div className="meta">
                    {engine
                      ? "What happens:"
                      : `${items.length} item${items.length === 1 ? "" : "s"}. Processes get a polite stop first; files go to the Trash.`}
                  </div>
                  <div className="items">{items.map((p) => <div key={p.id}>{p.label}</div>)}</div>
                </>
              )}
              {error ? <div className="tag alert">{error}</div> : null}
              <div className="foot">
                <span className="sp" />
                <button className="btn glass" disabled={busy} onClick={close}>Cancel</button>
                {items.length ? (
                  <button className="btn" disabled={busy} onClick={confirm}>{busy ? "Working…" : "Confirm"}</button>
                ) : null}
              </div>
            </>
          )}
        </div>
      </div>
    ) : null;

  return { ask, element };
}

/** Area sparkline that stretches to its box. */
export function Spark({ values, max, className }: { values: number[]; max?: number; className?: string }) {
  const id = useId();
  const w = 300;
  const h = 46;
  if (values.length < 2) return <svg className={className} viewBox={`0 0 ${w} ${h}`} />;
  const hi = Math.max(max ?? 0, ...values, 1e-9);
  const pts = values.map((v, i) => `${((i / (values.length - 1)) * w).toFixed(1)},${(h - (v / hi) * (h - 6) - 1).toFixed(1)}`);
  return (
    <svg className={className} viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none">
      <defs>
        <linearGradient id={id} x1="0" x2="0" y1="0" y2="1">
          <stop offset="0" stopColor="#c9c3ff" stopOpacity="0.32" />
          <stop offset="1" stopColor="#c9c3ff" stopOpacity="0" />
        </linearGradient>
      </defs>
      <path d={`M0,${h} L${pts.join(" L")} L${w},${h} Z`} fill={`url(#${id})`} />
      <polyline points={pts.join(" ")} fill="none" stroke="#e4e0ff" strokeWidth="1.5" vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
    </svg>
  );
}

/** Time chart with a light grid and axis labels, drawn at the box's real size. */
export function Chart({
  points,
  max,
  format,
}: {
  points: { t: number; v: number }[];
  max?: number;
  format: (v: number) => string;
}) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  const id = useId();
  const padL = 44;
  const padB = 20;
  const cw = Math.max(0, w - padL);
  const ch = Math.max(0, h - padB);
  let body: ReactNode = null;
  if (points.length >= 2 && cw > 0 && ch > 0) {
    const hi = Math.max(max ?? 0, ...points.map((p) => p.v), 1e-9);
    const t0 = points[0].t;
    const t1 = points[points.length - 1].t;
    const x = (t: number) => padL + ((t - t0) / Math.max(1, t1 - t0)) * cw;
    const y = (v: number) => ch - (v / hi) * (ch - 8);
    const line = points.map((p) => `${x(p.t).toFixed(1)},${y(p.v).toFixed(1)}`).join(" L");
    const ticks = [0, 0.5, 1];
    const times = [t0, (t0 + t1) / 2, t1];
    body = (
      <>
        <defs>
          <linearGradient id={id} x1="0" x2="0" y1="0" y2="1">
            <stop offset="0" stopColor="#c9c3ff" stopOpacity="0.3" />
            <stop offset="1" stopColor="#c9c3ff" stopOpacity="0" />
          </linearGradient>
        </defs>
        {ticks.map((f) => (
          <g key={f}>
            <line x1={padL} x2={w} y1={y(hi * f)} y2={y(hi * f)} stroke="rgba(255,255,255,0.08)" strokeDasharray={f ? "2 4" : undefined} />
            <text x={padL - 8} y={y(hi * f) + 3.5} textAnchor="end">{format(hi * f)}</text>
          </g>
        ))}
        {times.map((t, i) => (
          <text key={i} x={x(t)} y={h - 4} textAnchor={i === 0 ? "start" : i === 2 ? "end" : "middle"}>{clock(t, t1 - t0)}</text>
        ))}
        <path d={`M${x(t0)},${ch} L${line} L${x(t1)},${ch} Z`} fill={`url(#${id})`} />
        <path d={`M${line}`} fill="none" stroke="#e4e0ff" strokeWidth="1.6" strokeLinejoin="round" />
      </>
    );
  }
  return (
    <div className="chart" ref={ref}>
      {points.length < 2 ? <div className="empty" style={{ height: "100%" }}>History builds up while Prism runs.</div> : <svg>{body}</svg>}
    </div>
  );
}

function clock(t: number, span: number): string {
  const d = new Date(t * 1000);
  if (span > 2 * 86400) return d.toLocaleDateString([], { month: "short", day: "numeric" });
  return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

export interface TreeItem {
  key: string;
  value: number;
  label: string;
  sub?: string;
  detail?: string;
  category: string;
}

/** Squarified treemap: each block's area is its share. Fills its box. */
export function Treemap({ items, onPick }: { items: TreeItem[]; onPick?: (i: TreeItem) => void }) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  // Lay out in a unit box with the real aspect ratio, place by percentage:
  // the map always fills its box exactly, even mid-resize.
  const aspect = w > 0 && h > 0 ? w / h : 1.6;
  const rects = squarify(items.map((i) => i.value), 0, 0, aspect, 1);
  const pw = w || 800;
  const ph = h || 500;
  return (
    <div className="tree" ref={ref}>
      {rects.map((r, n) => {
        const it = items[n];
        const rw = (r.w / aspect) * pw;
        const rh = r.h * ph;
        const big = rw > 96 && rh > 56;
        const mid = rw > 56 && rh > 30;
        return (
          <div
            key={it.key}
            className="tile"
            title={`${it.label} · ${it.sub ?? ""}`}
            onClick={() => onPick?.(it)}
            style={{
              left: `calc(${(r.x / aspect) * 100}% + 2px)`,
              top: `calc(${r.y * 100}% + 2px)`,
              width: `calc(${(r.w / aspect) * 100}% - 4px)`,
              height: `calc(${r.h * 100}% - 4px)`,
              background: `linear-gradient(160deg, ${tint(it.category, 0.3)}, ${tint(it.category, 0.14)})`,
              boxShadow: `inset 0 0 0 0.5px ${tint(it.category, 0.5)}, inset 0 1px 0 rgba(255,255,255,0.18)`,
              padding: big ? undefined : "6px 7px",
            }}
          >
            {mid ? (
              <>
                <div className="t ellipsis">{it.label}</div>
                {big ? (
                  <div>
                    <div className="v ellipsis">{it.sub}</div>
                    {it.detail && rh > 76 ? <div className="s ellipsis">{it.detail}</div> : null}
                  </div>
                ) : null}
              </>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}

export interface Rect { x: number; y: number; w: number; h: number }

export function squarify(values: number[], x: number, y: number, w: number, h: number): Rect[] {
  const total = values.reduce((a, b) => a + b, 0);
  if (!total) return [];
  const areas = values.map((v) => (v / total) * w * h);
  const out: Rect[] = [];
  const worst = (row: number[], side: number) => {
    const s = row.reduce((a, b) => a + b, 0);
    const mx = Math.max(...row);
    const mn = Math.min(...row);
    return Math.max((side * side * mx) / (s * s), (s * s) / (side * side * mn));
  };
  let i = 0;
  while (i < areas.length) {
    const side = Math.min(w, h);
    const row = [areas[i]];
    let j = i + 1;
    while (j < areas.length && worst([...row, areas[j]], side) <= worst(row, side)) row.push(areas[j++]);
    const s = row.reduce((a, b) => a + b, 0);
    if (w >= h) {
      const cw = s / h;
      let yy = y;
      for (const a of row) {
        out.push({ x, y: yy, w: cw, h: a / cw });
        yy += a / cw;
      }
      x += cw;
      w -= cw;
    } else {
      const rh = s / w;
      let xx = x;
      for (const a of row) {
        out.push({ x: xx, y, w: a / rh, h: rh });
        xx += a / rh;
      }
      y += rh;
      h -= rh;
    }
    i = j;
  }
  return out;
}

/** Re-render every few seconds so relative times ("4 min") stay current. */
export function useTick(ms: number) {
  const [, set] = useState(0);
  useEffect(() => {
    const t = window.setInterval(() => set((n) => n + 1), ms);
    return () => window.clearInterval(t);
  }, [ms]);
}

/* ---- sortable tables ------------------------------------------------------ */

export type Sort<K extends string> = { key: K; desc: boolean };

/** Which column a table is sorted by. Clicking the same column again flips the order. */
export function useSort<K extends string>(key: K, desc = true) {
  const [s, setS] = useState<Sort<K>>({ key, desc });
  const by = (k: K, firstDesc: boolean) => setS((p) => (p.key === k ? { key: k, desc: !p.desc } : { key: k, desc: firstDesc }));
  return [s, by] as const;
}

/** Sorts a copy of `list` by the column in `s`; ties keep their order. */
export function sortBy<T, K extends string>(list: T[], s: Sort<K>, get: Partial<Record<K, (x: T) => number | string>>): T[] {
  const f = get[s.key];
  if (!f) return list;
  const d = s.desc ? -1 : 1;
  return [...list].sort((a, b) => {
    const x = f(a);
    const y = f(b);
    return d * (typeof x === "string" || typeof y === "string" ? String(x).localeCompare(String(y)) : x - y);
  });
}

/** A column header that sorts the table. Numbers sort biggest first; words A to Z. */
export function SortHead<K extends string>({
  k,
  s,
  by,
  num,
  children,
}: {
  k: K;
  s: Sort<K>;
  by: (k: K, firstDesc: boolean) => void;
  num?: boolean;
  children: ReactNode;
}) {
  const on = s.key === k;
  return (
    <button
      type="button"
      className={`sh${num ? " num" : ""}${on ? " on" : ""}`}
      onClick={() => by(k, !!num)}
      aria-sort={on ? (s.desc ? "descending" : "ascending") : "none"}
    >
      <span className="ellipsis">{children}</span>
      <i aria-hidden>{on ? (s.desc ? "↓" : "↑") : "↓"}</i>
    </button>
  );
}

/** A CPU number for a table; work using next to nothing reads "idle". */
export function Load({ c, strong }: { c: number; strong?: boolean }) {
  const idle = c < 0.005;
  return <span className={`num${idle ? " idle" : strong ? " strong" : ""}`}>{load(c)}</span>;
}
