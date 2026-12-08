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
  vm_mem: number;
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
