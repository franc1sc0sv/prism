// Units: memory in binary GB (like Activity Monitor), disk in decimal GB (like Finder),
// CPU in cores (never percentages above 100).

export function mem(bytes: number): string {
  const g = bytes / 2 ** 30;
  if (g >= 10) return `${g.toFixed(0)} GB`;
  if (g >= 1) return `${g.toFixed(1)} GB`;
  return `${Math.round(bytes / 2 ** 20)} MB`;
}

export function disk(bytes: number): string {
  const g = bytes / 1e9;
  if (g >= 1000) return `${(g / 1000).toFixed(1)} TB`;
  if (g >= 10) return `${g.toFixed(0)} GB`;
  return `${g.toFixed(1)} GB`;
}

/** CPU for a table cell: work that uses next to nothing reads "idle", not 0.00. */
export function load(c: number): string {
  if (c < 0.005) return "idle";
  return cores(c);
}

export function cores(c: number): string {
  if (c >= 10) return c.toFixed(1);
  if (c >= 0.995) return c.toFixed(1);
  return c.toFixed(2);
}

export function rate(bytesPerSec: number): string {
  const m = bytesPerSec / 1e6;
  if (m >= 10) return `${m.toFixed(0)} MB/s`;
  if (m >= 0.1) return `${m.toFixed(1)} MB/s`;
  return `${Math.round(bytesPerSec / 1e3)} KB/s`;
}

export function ago(unixSeconds: number, now = Date.now() / 1000): string {
  const s = Math.max(0, now - unixSeconds);
  if (s < 90) return `${Math.round(s)} s`;
  if (s < 5400) return `${Math.round(s / 60)} min`;
  if (s < 172800) return `${Math.round(s / 3600)} h`;
  return `${Math.round(s / 86400)} d`;
}

export function initials(name: string): string {
  const words = name.replace(/[^A-Za-z0-9 ]/g, " ").split(/\s+/).filter(Boolean);
  if (words.length >= 2) return (words[0][0] + words[1][0]).toUpperCase();
  const w = words[0] ?? "?";
  return (w[0].toUpperCase() + (w[1] ?? "")).slice(0, 2);
}

export const CATEGORY_TITLES: Record<string, string> = {
  agent: "AI agents",
  vm: "Virtual machines",
  app: "Apps",
  service: "Services",
  devtool: "Dev tools",
  background: "Background",
  system: "macOS",
  unclassified: "Unclassified",
};

export const KIND_TITLES: Record<string, string> = {
  database: "Databases",
  cache: "Caches",
  queue: "Queues",
  mail: "Mail",
  storage: "Storage",
  search: "Search",
  web: "Web",
  other: "Other",
};
