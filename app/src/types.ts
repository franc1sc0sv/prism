// Mirrors the JSON from `prism daemon` (crates/prism-core/src/snapshot.rs).

export type Category = "agent" | "vm" | "app" | "service" | "devtool" | "background" | "system" | "unclassified";

export interface Snapshot {
  ts: number;
  machine: { model: string; chip: string; cores: number; p_cores: number; e_cores: number; mem_total: number };
  cpu: { busy: number; cores: number };
  memory: {
    total: number;
    used: number;
    app: number;
    wired: number;
    compressed: number;
    cached: number;
    swap_used: number;
    swap_total: number;
    pressure: number;
  };
  disk: { mount: string; total: number; used: number; free: number };
  net: { rx_rate: number; tx_rate: number };
  categories: { category: Category; title: string; cores: number; mem: number; count: number }[];
  groups: Group[];
  agents: AgentSession[];
  docker: DockerState;
  local_services: LocalService[];
  services: ServiceGroup[];
  ports: PortRow[];
  findings: Finding[];
  process_count: number;
  own: { cores: number; mem: number; tick_ms: number };
}

export interface Group {
  category: Category;
  label: string;
  cores: number;
  mem: number;
  count: number;
  ports: number[];
  projects: string[];
  agents: number[];
  orphans: number;
  procs: ProcRow[];
}

export interface ProcRow {
  pid: number;
  name: string;
  path: string;
  cores: number;
  mem: number;
  ports: number[];
  app: string | null;
  agent: number | null;
  project: string | null;
  orphan: boolean;
}

export interface AgentSession {
  pid: number;
  label: string;
  host: string;
  project: string | null;
  cwd: string | null;
  started: number;
  cores: number;
  mem: number;
  children: { category: Category; label: string; count: number }[];
  ports: number[];
}

export interface Container {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  health: string | null;
  created: number;
  ports: { host_port: number; container_port: number; host_ip: string }[];
  compose_project: string | null;
  labels: Record<string, string>;
  cores: number | null;
  mem: number | null;
}

export interface DockerState {
  status: "absent" | "ok" | "unresponsive";
  socket: string | null;
  containers: Container[];
  checked: number;
  vm_cores: number;
  /** What the VM has claimed from the Mac (Activity Monitor's number). */
  vm_mem: number;
  /** The part of vm_mem in RAM right now; the rest is compressed or swapped out. */
  vm_resident?: number;
  /** The most the VM may take (its setting in Docker), 0 when unknown. */
  vm_limit?: number;
  /** What the running containers use inside the VM. */
  containers_mem?: number;
}

export interface LocalService {
  pid: number;
  label: string;
  ports: number[];
  cores: number;
  mem: number;
  started_by: string;
}

export interface ServiceGroup {
  key: string;
  name: string;
  kind: string;
  containers: string[];
  local: number[];
  running: number;
  stopped: number;
  unhealthy: number;
  leftovers: number;
  cores: number;
  mem: number;
}

export interface Finding {
  id: string;
  level: "high" | "medium" | "low";
  value: string;
  text: string;
  action: string | null;
}

export interface HistoryPoint {
  t: number;
  cpu: number;
  mem: number;
  swap: number;
  disk: number;
  rx: number;
  tx: number;
  ctr: number;
  agents: number;
  g: [string, string, number, number][];
}

export interface ActionPreview {
  action: string;
  preview?: { kind: string; id: string; label: string }[];
  results?: { id: string; label: string; ok: boolean; error: string | null }[];
}

export interface PortRow {
  port: number;
  addrs: string[];
  public: boolean;
  pid: number;
  process: string;
  path: string;
  category: Category;
  label: string;
  project: string | null;
  agent: string | null;
  container: string | null;
  image: string | null;
  started: number;
  cores: number;
  mem: number;
}

// ---- session recordings ----

export type SessionKind = "agent" | "command" | "app";

/** One point on a session's timeline. */
export interface SessionSample {
  t: number;
  /** Cores this session used. */
  c: number;
  /** Its memory, in bytes. */
  m: number;
  /** Cores busy on the whole Mac at the same time. */
  b: number;
}

export interface SessionFlag {
  id: "slowed" | "memory" | "heavier" | "bigger" | "slower" | "leak" | "hog" | string;
  level: "high" | "medium" | "low";
  text: string;
}

export interface Session {
  id: string;
  kind: SessionKind;
  label: string;
  category: Category;
  project: string | null;
  host: string | null;
  /** For a command an agent ran (or an agent another agent started): that session's id. */
  parent: string | null;
  pid: number | null;
  start: number;
  /** null while running. */
  end: number | null;
  last: number;
  observed: number;
  cpu_s: number;
  peak_cores: number;
  avg_mem: number;
  peak_mem: number;
  peak_procs: number;
  procs: number;
  /** Seconds the whole Mac's CPU was saturated during this session. */
  busy_s: number;
  /** While the Mac was saturated: this session's CPU and the whole Mac's, in core-seconds. */
  own_busy?: number;
  mac_busy?: number;
  /** Seconds memory was under pressure. */
  tight_s: number;
  /** While memory was under pressure: this session's memory and the Mac's in use, in byte-seconds. */
  own_tight?: number;
  mac_tight?: number;
  /** Who else held the most memory while memory was under pressure (byte-seconds). */
  holders?: { label: string; kind: SessionKind; mem_s: number }[];
  others: { label: string; kind: SessionKind; cpu_s: number }[];
  flags: SessionFlag[];
  series?: SessionSample[];
}

export interface GroupUsage {
  category: string;
  label: string;
  core_h: number;
  avg_cores: number;
  peak_cores: number;
  sat_core_h: number;
  gb_h: number;
  avg: number;
  peak: number;
  peak_t: number;
  held_in_growth: number;
  grew_in_growth: number;
  tight_gb_h: number;
}

export interface ContainerUsage {
  name: string;
  image: string;
  gb_h: number;
  avg: number;
  peak: number;
  core_h: number;
  first: number;
  last: number;
}

export interface Usage {
  since: number;
  until: number;
  hours: number;
  points: number;
  cores: number;
  avg_cpu: number;
  peak_cpu: number;
  saturated_hours: number;
  avg_used: number;
  peak_used: number;
  peak_swap: number;
  swap_start: number;
  swap_end: number;
  peak_compressed: number;
  tight_hours: number;
  tight_known_hours: number;
  growth_hours: number;
  swap_growth: number;
  compressed_growth: number;
  groups: GroupUsage[];
  containers: ContainerUsage[];
  docker: { vm_gb_h: number; containers_gb_h: number; extra_avg: number; extra_peak: number } | null;
}

export interface Cost {
  kind: SessionKind;
  label: string;
  project: string | null;
  runs: number;
  running: number;
  core_h: number;
  hours: number;
  gb_h: number;
  peak_mem: number;
  avg_peak_mem: number;
  saturated_runs: number;
  squeeze_runs: number;
  slowed_runs: number;
  leak_runs: number;
  last: number;
}

export interface Hint {
  level: "high" | "medium" | "low";
  text: string;
  action?: string;
}

export interface Report {
  usage: Usage;
  costs: Cost[];
  hints: Hint[];
}

export interface Usual {
  runs: number;
  cpu_s: number;
  peak_mem: number;
  duration: number;
}

export interface SessionDetail {
  session: Session;
  usual: Usual | null;
  children: Session[];
}
