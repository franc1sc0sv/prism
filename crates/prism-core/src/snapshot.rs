//! Builds the full picture the UI, CLI and MCP server read: machine totals,
//! categories, groups, agent sessions, services, ports and findings.
//!
//! The collector is incremental: processes every tick (cheap), ports every few
//! ticks, Docker on its own thread so a stuck engine never blocks anything.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::classify::{Category, Classifier, Proc, RulePack};
use crate::docker::{Container, Docker};
use crate::ports::{self, Listen};
use crate::sampler::Sampler;
use crate::system::{self, Disk, Machine, Memory, NetCounters};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Snapshot {
    pub ts: u64,
    pub machine: Machine,
    pub cpu: Cpu,
    pub memory: Memory,
    pub disk: Disk,
    pub net: Net,
    pub categories: Vec<CategoryRow>,
    pub groups: Vec<GroupRow>,
    pub agents: Vec<AgentSession>,
    pub docker: DockerState,
    pub local_services: Vec<LocalService>,
    /// Containers and local servers grouped by what they are.
    pub services: Vec<crate::services::ServiceGroup>,
    /// Every listening TCP port with who owns it.
    #[serde(default)]
    pub ports: Vec<PortRow>,
    pub findings: Vec<Finding>,
    pub process_count: usize,
    /// Prism's own cost, so it can prove it is light.
    pub own: Own,
}

/// One listening port and what is behind it.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PortRow {
    pub port: u16,
    /// Addresses it is bound to ("127.0.0.1", "::", …).
    pub addrs: Vec<String>,
    /// Reachable from other machines (not loopback only).
    pub public: bool,
    pub pid: i32,
    pub process: String,
    pub path: String,
    pub category: Category,
    /// The group it belongs to ("Postgres", "Dev servers", "Spotify"…).
    pub label: String,
    pub project: Option<String>,
    /// The AI agent session that started it: "Claude Code · my-app".
    pub agent: Option<String>,
    /// Docker container published on this port, when the owner is Docker.
    pub container: Option<String>,
    pub image: Option<String>,
    pub started: u64,
    pub cores: f64,
    pub mem: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Cpu {
    pub busy: f64,
    pub cores: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Net {
    pub rx_rate: f64,
    pub tx_rate: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryRow {
    pub category: Category,
    pub title: String,
    pub cores: f64,
    pub mem: u64,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupRow {
    pub category: Category,
    pub label: String,
    pub cores: f64,
    pub mem: u64,
    pub count: usize,
    pub ports: Vec<u16>,
    pub projects: Vec<String>,
    /// Agent sessions this group descends from, by agent pid.
    pub agents: Vec<i32>,
    pub orphans: usize,
    pub procs: Vec<ProcRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcRow {
    pub pid: i32,
    pub name: String,
    pub path: String,
    pub cores: f64,
    pub mem: u64,
    pub ports: Vec<u16>,
    pub app: Option<String>,
    pub agent: Option<i32>,
    pub project: Option<String>,
    pub orphan: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSession {
    pub pid: i32,
    pub label: String,
    /// Where it runs: the app it was launched from (terminal, editor, desktop app).
    pub host: String,
    pub project: Option<String>,
    pub cwd: Option<String>,
    pub started: u64,
    /// Own cost plus everything it started.
    pub cores: f64,
    pub mem: u64,
    pub children: Vec<ChildSummary>,
    pub ports: Vec<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChildSummary {
    pub category: Category,
    pub label: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DockerState {
    /// "absent", "ok", "unresponsive"
    pub status: String,
    pub socket: Option<String>,
    pub containers: Vec<Container>,
    pub checked: u64,
    pub vm_cores: f64,
    /// What the VM has claimed from the Mac (Activity Monitor's number).
    pub vm_mem: u64,
    /// The part of `vm_mem` in RAM right now; the rest is compressed or swapped out.
    #[serde(default)]
    pub vm_resident: u64,
    /// The most memory the VM may take (its setting in the engine), 0 when unknown.
    #[serde(default)]
    pub vm_limit: u64,
    /// Memory the running containers use inside the VM.
    #[serde(default)]
    pub containers_mem: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalService {
    pub pid: i32,
    pub label: String,
    pub ports: Vec<u16>,
    pub cores: f64,
    pub mem: u64,
    /// launchd, Homebrew, an app, an agent session, a terminal…
    pub started_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    /// Stable id, e.g. "disk-low", "leftover-containers".
    pub id: String,
    /// "high" | "medium" | "low"
    pub level: String,
    pub value: String,
    pub text: String,
    /// What fixing it would do, as a structured action the app can preview.
    pub action: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Own {
    pub cores: f64,
    pub mem: u64,
    pub tick_ms: f64,
}

pub struct Collector {
    sampler: Sampler,
    classifier: Classifier,
    machine: Machine,
    ports: HashMap<i32, Vec<Listen>>,
    ports_at: Option<Instant>,
    net_prev: Option<(Instant, NetCounters)>,
    docker: Arc<Mutex<DockerState>>,
    docker_started: bool,
    me: i32,
    /// Records the life of every session (agent, command, app); see `sessions`.
    pub recorder: crate::sessions::Recorder,
    cpu_prev: Option<(Instant, system::CpuTicks)>,
}

impl Collector {
    pub fn new(rules: RulePack) -> Self {
        Self {
            sampler: Sampler::new(),
            classifier: Classifier::new(rules),
            machine: system::machine(),
            ports: HashMap::new(),
            ports_at: None,
            net_prev: None,
            docker: Arc::new(Mutex::new(DockerState { status: "absent".into(), ..Default::default() })),
            docker_started: false,
            me: std::process::id() as i32,
            recorder: crate::sessions::Recorder::new(),
            cpu_prev: None,
        }
    }

    /// Polls Docker on a background thread every `every`. A slow engine only makes
    /// the Docker data older; it never delays a snapshot.
    pub fn start_docker(&mut self, every: Duration) {
        if self.docker_started {
            return;
        }
        self.docker_started = true;
        let state = self.docker.clone();
        std::thread::Builder::new()
            .name("docker".into())
            .spawn(move || {
                // Counters from the previous poll, to turn CPU time into cores.
                let mut before: HashMap<String, crate::docker::Usage> = HashMap::new();
                loop {
                let next = match Docker::detect() {
                    None => DockerState { status: "absent".into(), checked: now(), ..Default::default() },
                    Some(d) => {
                        let socket = Some(d.socket().display().to_string());
                        match d.containers() {
                            Ok(mut containers) => {
                                let mut seen = HashMap::new();
                                let mut total = 0;
                                for c in containers.iter_mut().filter(|c| c.state == "running") {
                                    let Ok(u) = d.usage(&c.id) else { continue };
                                    c.mem = Some(u.mem);
                                    c.cores = Some(before.get(&c.id).map_or(0.0, |b| u.cores_since(b)));
                                    total += u.mem;
                                    seen.insert(c.id.clone(), u);
                                }
                                before = seen;
                                let vm_limit = d.vm_limit().unwrap_or(0);
                                DockerState { status: "ok".into(), socket, containers, checked: now(), vm_limit, containers_mem: total, ..Default::default() }
                            }
                            Err(_) => {
                                // Keep the last known list, but say the engine is not answering.
                                let prev = state.lock().unwrap().containers.clone();
                                DockerState { status: "unresponsive".into(), socket, containers: prev, checked: now(), ..Default::default() }
                            }
                        }
                    }
                };
                *state.lock().unwrap() = next;
                std::thread::sleep(every);
                }
            })
            .ok();
    }

    /// True once the Docker thread has finished its first check.
    pub fn docker_ready(&self) -> bool {
        self.docker.lock().unwrap().checked != 0
    }

    /// One snapshot. Call it at the cadence you need; the first call has no CPU rates.
    pub fn collect(&mut self) -> Snapshot {
        let t0 = Instant::now();
        let raw = self.sampler.sample();
        let procs = self.classifier.classify(&mut self.sampler, raw);

        // Ports change rarely and cost one call per socket: refresh every 10 s.
        if self.ports_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            self.ports.clear();
            for p in &procs {
                if p.category == Category::System && p.info.uid == 0 {
                    continue;
                }
                let l = ports::listening(p.info.pid);
                if !l.is_empty() {
                    self.ports.insert(p.info.pid, l);
                }
            }
            self.ports_at = Some(Instant::now());
        }

        let memory = system::memory();
        let disk = system::disk();
        let counters = system::net_counters();
        let now_i = Instant::now();
        let net = match self.net_prev {
            Some((t, prev)) => {
                let dt = now_i.duration_since(t).as_secs_f64().max(0.001);
                Net {
                    rx_rate: counters.rx.saturating_sub(prev.rx) as f64 / dt,
                    tx_rate: counters.tx.saturating_sub(prev.tx) as f64 / dt,
                }
            }
            None => Net::default(),
        };
        self.net_prev = Some((now_i, counters));

        // Busy cores from the host counters (they include root processes); the sum of
        // readable processes is the fallback.
        let proc_busy: f64 = procs.iter().map(|p| p.info.cores).sum();
        let cores = self.machine.cores as f64;
        let ticks = system::cpu_ticks();
        let (busy, dt) = match (self.cpu_prev, ticks) {
            (Some((t, prev)), Some(cur)) if cur.total > prev.total => {
                let share = (cur.busy - prev.busy) as f64 / (cur.total - prev.total) as f64;
                (share * cores, now_i.duration_since(t).as_secs_f64())
            }
            (Some((t, _)), _) => (proc_busy, now_i.duration_since(t).as_secs_f64()),
            _ => (proc_busy, 0.0),
        };
        if let Some(cur) = ticks {
            self.cpu_prev = Some((now_i, cur));
        }
        if dt > 0.0 {
            let tick = crate::sessions::MachineTick { t: now(), dt, cores: self.machine.cores, busy, pressure: memory.pressure, used: memory.used };
            let sampler = &mut self.sampler;
            self.recorder.observe(tick, &procs, &mut |p: &Proc| {
                let args = sampler.args(&p.info).map(str::to_string).unwrap_or_default();
                (crate::sessions::command_label(&args, &p.info.name), crate::sessions::command_sig(&args))
            });
        } else {
            self.cpu_prev.get_or_insert((now_i, ticks.unwrap_or_default()));
        }
        let categories = categories(&procs);
        let groups = self.groups(&procs);
        let agents = self.agents(&procs);
        let local_services = self.local_services(&procs);

        let mut docker = self.docker.lock().unwrap().clone();
        if let Some(vm) = groups.iter().find(|g| g.category == Category::Vm && is_container_runtime(&g.label)) {
            docker.vm_cores = vm.cores;
            docker.vm_mem = vm.mem;
            docker.vm_resident = procs.iter().filter(|p| p.category == Category::Vm && p.label == vm.label).map(|p| p.info.resident).sum();
        }

        let own = procs.iter().find(|p| p.info.pid == self.me).map(|p| Own {
            cores: p.info.cores,
            mem: p.info.mem,
            tick_ms: 0.0,
        });

        let services = crate::services::group(&docker.containers, &local_services);
        let ports = self.port_rows(&procs, &docker);
        let mut snap = Snapshot {
            ts: now(),
            machine: self.machine.clone(),
            cpu: Cpu { busy: busy.min(self.machine.cores as f64), cores: self.machine.cores },
            memory,
            disk,
            net,
            categories,
            groups,
            agents,
            docker,
            services,
            local_services,
            ports,
            findings: Vec::new(),
            process_count: procs.len(),
            own: own.unwrap_or_default(),
        };
        snap.findings = findings(&snap, &procs);
        snap.own.tick_ms = t0.elapsed().as_secs_f64() * 1000.0;
        snap
    }

    fn port_rows(&self, procs: &[Proc], docker: &DockerState) -> Vec<PortRow> {
        let by_pid: HashMap<i32, &Proc> = procs.iter().map(|p| (p.info.pid, p)).collect();
        let mut rows: BTreeMap<(u16, i32), PortRow> = BTreeMap::new();
        for (pid, listens) in &self.ports {
            let Some(p) = by_pid.get(pid) else { continue };
            let agent = p.agent.and_then(|a| by_pid.get(&a)).map(|a| match &a.project {
                Some(proj) => format!("{} · {proj}", a.label),
                None => a.label.clone(),
            });
            for l in listens {
                let row = rows.entry((l.port, *pid)).or_insert_with(|| {
                    let ctr = docker.containers.iter().find(|c| c.ports.iter().any(|m| m.host_port == l.port));
                    PortRow {
                        port: l.port,
                        addrs: Vec::new(),
                        public: false,
                        pid: *pid,
                        process: p.info.name.clone(),
                        path: p.info.path.clone(),
                        category: p.category,
                        label: p.label.clone(),
                        project: p.project.clone(),
                        agent: agent.clone(),
                        container: ctr.map(|c| c.name.clone()),
                        image: ctr.map(|c| c.image.clone()),
                        started: p.info.start,
                        cores: p.info.cores,
                        mem: p.info.mem,
                    }
                });
                if !row.addrs.contains(&l.addr) {
                    row.addrs.push(l.addr.clone());
                }
                row.public |= l.public;
            }
        }
        rows.into_values().collect()
    }

    fn port_list(&self, pid: i32) -> Vec<u16> {
        let mut v: Vec<u16> = self.ports.get(&pid).map(|l| l.iter().map(|x| x.port).collect()).unwrap_or_default();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn groups(&self, procs: &[Proc]) -> Vec<GroupRow> {
        let mut map: HashMap<(Category, String), GroupRow> = HashMap::new();
        for p in procs {
            let ports = self.port_list(p.info.pid);
            let g = map.entry((p.category, p.label.clone())).or_insert_with(|| GroupRow {
                category: p.category,
                label: p.label.clone(),
                cores: 0.0,
                mem: 0,
                count: 0,
                ports: Vec::new(),
                projects: Vec::new(),
                agents: Vec::new(),
                orphans: 0,
                procs: Vec::new(),
            });
            g.cores += p.info.cores;
            g.mem += p.info.mem;
            g.count += 1;
            g.ports.extend(&ports);
            if let Some(pr) = &p.project
                && !g.projects.contains(pr)
            {
                g.projects.push(pr.clone());
            }
            if let Some(a) = p.agent
                && !g.agents.contains(&a)
            {
                g.agents.push(a);
            }
            g.orphans += p.orphan as usize;
            g.procs.push(ProcRow {
                pid: p.info.pid,
                name: p.info.name.clone(),
                path: p.info.path.clone(),
                cores: p.info.cores,
                mem: p.info.mem,
                ports,
                app: p.app.clone(),
                agent: p.agent,
                project: p.project.clone(),
                orphan: p.orphan,
            });
        }
        let mut v: Vec<GroupRow> = map.into_values().collect();
        for g in &mut v {
            g.ports.sort_unstable();
            g.ports.dedup();
            g.procs.sort_by(|a, b| b.cores.total_cmp(&a.cores).then(b.mem.cmp(&a.mem)));
        }
        v.sort_by(|a, b| b.cores.total_cmp(&a.cores).then(b.mem.cmp(&a.mem)));
        v
    }

    fn agents(&self, procs: &[Proc]) -> Vec<AgentSession> {
        let mut out = Vec::new();
        for a in procs.iter().filter(|p| p.category == Category::Agent && p.agent.is_none()) {
            let tree: Vec<&Proc> = procs.iter().filter(|p| p.agent == Some(a.info.pid)).collect();
            let mut kids: BTreeMap<(Category, String), usize> = BTreeMap::new();
            let mut ports = self.port_list(a.info.pid);
            for k in &tree {
                if k.category != Category::System {
                    *kids.entry((k.category, k.label.clone())).or_default() += 1;
                }
                ports.extend(self.port_list(k.info.pid));
            }
            ports.sort_unstable();
            ports.dedup();
            out.push(AgentSession {
                pid: a.info.pid,
                label: a.label.clone(),
                host: a.app.clone().unwrap_or_else(|| "Terminal".into()),
                project: a.project.clone(),
                cwd: crate::sampler::cwd(a.info.pid),
                started: a.info.start,
                cores: a.info.cores + tree.iter().map(|p| p.info.cores).sum::<f64>(),
                mem: a.info.mem + tree.iter().map(|p| p.info.mem).sum::<u64>(),
                children: kids.into_iter().map(|((category, label), count)| ChildSummary { category, label, count }).collect(),
                ports,
            });
        }
        out.sort_by(|a, b| b.cores.total_cmp(&a.cores));
        out
    }

    /// Servers running on this Mac outside containers: anything listening on a port
    /// that is a known service kind, or a background daemon, or a dev tool server.
    fn local_services(&self, procs: &[Proc]) -> Vec<LocalService> {
        let by_pid: HashMap<i32, &Proc> = procs.iter().map(|p| (p.info.pid, p)).collect();
        let mut out = Vec::new();
        for p in procs {
            let ports = self.port_list(p.info.pid);
            let is_service = p.category == Category::Service;
            if ports.is_empty() && !is_service {
                continue;
            }
            if !matches!(p.category, Category::Service | Category::Devtool | Category::Background | Category::Unclassified) {
                continue;
            }
            // Only the top process of a multi-process server (postgres forks workers).
            if by_pid.get(&p.info.ppid).is_some_and(|parent| parent.label == p.label && parent.category == p.category) {
                continue;
            }
            let started_by = if let Some(a) = p.agent.and_then(|a| by_pid.get(&a)) {
                format!("{} · {}", a.label, a.project.clone().unwrap_or_default())
            } else if p.info.ppid == 1 {
                if p.info.path.contains("/homebrew/") || p.info.path.contains("/Cellar/") { "Homebrew".into() } else { "launchd".into() }
            } else {
                p.app.clone().unwrap_or_else(|| "Terminal".into())
            };
            out.push(LocalService {
                pid: p.info.pid,
                label: p.label.clone(),
                ports,
                cores: p.info.cores,
                mem: p.info.mem,
                started_by,
            });
        }
        out.sort_by(|a, b| a.label.cmp(&b.label));
        out
    }
}

fn categories(procs: &[Proc]) -> Vec<CategoryRow> {
    let mut map: BTreeMap<Category, CategoryRow> = BTreeMap::new();
    for p in procs {
        let r = map.entry(p.category).or_insert(CategoryRow {
            category: p.category,
            title: p.category.title().to_string(),
            cores: 0.0,
            mem: 0,
            count: 0,
        });
        r.cores += p.info.cores;
        r.mem += p.info.mem;
        r.count += 1;
    }
    let mut v: Vec<CategoryRow> = map.into_values().collect();
    v.sort_by(|a, b| b.cores.total_cmp(&a.cores));
    v
}

fn is_container_runtime(app: &str) -> bool {
    let a = app.to_lowercase();
    ["docker", "orbstack", "colima", "rancher", "podman", "lima"].iter().any(|k| a.contains(k))
}

/// Generic problems worth showing. Thresholds are relative to the machine.
fn findings(s: &Snapshot, procs: &[Proc]) -> Vec<Finding> {
    let mut f = Vec::new();
    // Disk in decimal GB (like Finder), memory in binary GB (like Activity Monitor).
    let gb = |b: u64| b as f64 / 1e9;
    let gib = |b: u64| b as f64 / (1u64 << 30) as f64;

    if s.disk.total > 0 {
        let free_ratio = s.disk.free as f64 / s.disk.total as f64;
        if free_ratio < 0.10 {
            f.push(Finding {
                id: "disk-low".into(),
                level: (if free_ratio < 0.05 { "high" } else { "medium" }).into(),
                value: format!("{:.0} GB", gb(s.disk.free)),
                text: "left on disk".into(),
                action: Some("open:disk".into()),
            });
        }
    }
    if s.memory.total > 0 && s.memory.swap_used as f64 > s.memory.total as f64 * 0.25 {
        f.push(Finding {
            id: "swap-high".into(),
            level: (if s.memory.pressure >= 1 { "high" } else { "medium" }).into(),
            value: format!("{:.0} GB", gib(s.memory.swap_used)),
            text: "of memory pushed to swap".into(),
            action: Some("open:processes?sort=mem".into()),
        });
    }
    if s.docker.status == "unresponsive" {
        f.push(Finding {
            id: "docker-unresponsive".into(),
            level: "high".into(),
            value: format!("{:.1} cores", s.docker.vm_cores),
            text: "used by Docker, but its engine is not responding".into(),
            action: Some("open:services".into()),
        });
    }
    let running: Vec<&Container> = s.docker.containers.iter().filter(|c| c.state == "running").collect();
    let leftovers = crate::docker::leftovers(&s.docker.containers).iter().filter(|c| c.state == "running").count();
    if leftovers > 0 {
        f.push(Finding {
            id: "leftover-containers".into(),
            level: (if leftovers >= 10 { "high" } else { "medium" }).into(),
            value: leftovers.to_string(),
            text: "containers look left over from tests or scripts".into(),
            action: Some("clean:leftover-containers".into()),
        });
    }
    let unhealthy = running.iter().filter(|c| c.health.as_deref() == Some("unhealthy")).count();
    if unhealthy > 0 {
        f.push(Finding {
            id: "unhealthy-containers".into(),
            level: "medium".into(),
            value: unhealthy.to_string(),
            text: "containers report unhealthy".into(),
            action: Some("open:services?filter=unhealthy".into()),
        });
    }
    let orphans: Vec<&Proc> = procs.iter().filter(|p| p.orphan).collect();
    if !orphans.is_empty() {
        let mem: u64 = orphans.iter().map(|p| p.info.mem).sum();
        f.push(Finding {
            id: "orphans".into(),
            level: "low".into(),
            value: orphans.len().to_string(),
            text: format!("processes kept running after what started them quit ({:.1} GB)", gib(mem)),
            action: Some("clean:orphans".into()),
        });
    }
    // The same helper (e.g. an MCP server) started once per agent session.
    let mut per_label: HashMap<&str, Vec<i32>> = HashMap::new();
    for p in procs.iter().filter(|p| p.agent.is_some() && p.category != Category::System && p.category != Category::Agent) {
        let parent_is_agent = procs.iter().any(|a| a.info.pid == p.info.ppid && a.category == Category::Agent);
        if parent_is_agent {
            per_label.entry(p.label.as_str()).or_default().push(p.agent.unwrap());
        }
    }
    for (label, mut sessions) in per_label {
        sessions.sort_unstable();
        sessions.dedup();
        if sessions.len() >= 3 {
            f.push(Finding {
                id: format!("duplicate-helper:{label}"),
                level: "low".into(),
                value: sessions.len().to_string(),
                text: format!("copies of {label}, one per agent session"),
                action: Some("open:agents".into()),
            });
        }
    }
    f.sort_by_key(|x| match x.level.as_str() {
        "high" => 0,
        "medium" => 1,
        _ => 2,
    });
    f
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
