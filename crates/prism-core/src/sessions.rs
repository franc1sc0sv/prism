//! Session recordings: the life of everything that uses resources, from start to end.
//!
//! A *session* is one unit of work, recorded from the moment it appears until it ends:
//!
//! - **agent**: an AI agent session (Claude Code, Codex…) and every process it started.
//! - **command**: a command started from a shell (a terminal, an editor, or an agent's
//!   shell tool) and every process it started: `pnpm test`, `cargo build`, `docker compose up`.
//! - **app**: everything else that is not part of an agent or command, grouped like the
//!   Processes view ("Docker", "Chrome", "Postgres"…), from launch to quit.
//!
//! Every tick adds to each open session: CPU time, memory, process count, and whether the
//! Mac itself was saturated at that moment. When the Mac is saturated, the recorder also
//! notes who else was using the CPU, so a slow session can say what slowed it.
//!
//! The recorder is pure logic over classified processes, so it is tested with synthetic
//! process lists; the collector feeds it real ones.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::classify::{Category, Proc};

/// The Mac is "saturated" when at least this share of all cores is busy.
pub const SATURATED: f64 = 0.9;
/// At most this many points per session; older points are merged in pairs.
pub const MAX_POINTS: usize = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Agent,
    #[default]
    Command,
    App,
}

/// One point on a session's timeline.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
pub struct Sample {
    pub t: u64,
    /// Cores this session used.
    pub c: f64,
    /// Its memory, in bytes.
    pub m: u64,
    /// Cores busy on the whole Mac at the same time.
    pub b: f64,
}

/// Something else that used the CPU while the Mac was saturated during a session.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Other {
    pub label: String,
    pub kind: Kind,
    /// CPU it used during the saturated moments, in core-seconds.
    pub cpu_s: f64,
}

/// Something that held memory while memory was under pressure during a session.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Holder {
    pub label: String,
    pub kind: Kind,
    /// Memory it held during the pressured moments, in byte-seconds (divide by the
    /// session's `tight_s` for the average it held).
    pub mem_s: f64,
}

/// A judgement about a session, in plain words.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Flag {
    /// "cause", "slowed", "squeeze", "memory", "heavier", "bigger", "slower", "leak", "hog"
    pub id: String,
    /// "high" | "medium" | "low"
    pub level: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Session {
    pub id: String,
    pub kind: Kind,
    /// "Claude Code", "cargo test", "Docker"…
    pub label: String,
    pub category: Category,
    pub project: Option<String>,
    /// The app it runs in (a terminal, an editor…).
    pub host: Option<String>,
    /// For a command an agent ran: that agent session's id.
    pub parent: Option<String>,
    pub pid: Option<i32>,
    pub start: u64,
    /// None while it is still running.
    pub end: Option<u64>,
    /// Last time it was seen running.
    pub last: u64,
    /// Seconds Prism actually watched it (less than its age if it started before Prism).
    pub observed: f64,
    /// Total CPU, in core-seconds.
    pub cpu_s: f64,
    pub peak_cores: f64,
    pub avg_mem: u64,
    pub peak_mem: u64,
    /// Most processes it had at once, and how many different ones it ran overall.
    pub peak_procs: u32,
    pub procs: u32,
    /// Seconds during which the whole Mac's CPU was saturated.
    pub busy_s: f64,
    /// During those saturated seconds: this session's CPU and the whole Mac's, in
    /// core-seconds. When its share is large, it was the cause rather than a victim.
    #[serde(default)]
    pub own_busy: f64,
    #[serde(default)]
    pub mac_busy: f64,
    /// Seconds during which memory was under pressure.
    pub tight_s: f64,
    /// During those seconds: this session's memory and the whole Mac's memory in use,
    /// in byte-seconds. When its share is large, it was squeezing the others.
    #[serde(default)]
    pub own_tight: f64,
    #[serde(default)]
    pub mac_tight: f64,
    /// Who else held the most memory while memory was under pressure (largest first).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holders: Vec<Holder>,
    /// Who else used the CPU while the Mac was saturated (largest first).
    pub others: Vec<Other>,
    pub flags: Vec<Flag>,
    /// Fingerprint of the exact command (words and flags, hashed; never shown), so
    /// `cargo build` and `cargo build --release` are compared only with themselves.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sig: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<Sample>,
}

impl Session {
    pub fn running(&self) -> bool {
        self.end.is_none()
    }

    /// Wall time from start to end (or to now, while running).
    pub fn duration(&self) -> f64 {
        self.end.unwrap_or(self.last).saturating_sub(self.start) as f64
    }

    pub fn avg_cores(&self) -> f64 {
        if self.observed > 0.0 { self.cpu_s / self.observed } else { 0.0 }
    }

    /// Share of the watched time the Mac's CPU was saturated (0..1).
    pub fn busy_share(&self) -> f64 {
        if self.observed > 0.0 { (self.busy_s / self.observed).min(1.0) } else { 0.0 }
    }

    /// Its share of the memory in use while memory was under pressure (0..1).
    pub fn squeeze_share(&self) -> f64 {
        if self.mac_tight > 0.0 { (self.own_tight / self.mac_tight).min(1.0) } else { 0.0 }
    }

    /// Its share of the Mac's busy CPU while the Mac was saturated (0..1).
    pub fn cause_share(&self) -> f64 {
        if self.mac_busy > 0.0 { (self.own_busy / self.mac_busy).min(1.0) } else { 0.0 }
    }

    /// Sessions of the same kind of work are compared with each other.
    pub fn signature(&self) -> String {
        let kind = match self.kind {
            Kind::Agent => "agent",
            Kind::Command => "command",
            Kind::App => "app",
        };
        format!("{kind}|{}|{}|{}", self.label, self.project.as_deref().unwrap_or(""), self.sig)
    }

    /// Worth keeping once it ends: enough work to tell you something.
    pub fn worth_keeping(&self) -> bool {
        match self.kind {
            Kind::Agent => self.observed >= 10.0,
            // Commands an agent ran: anything that cost something (not every `sleep` or `ls`).
            Kind::Command if self.parent.is_some() => self.cpu_s >= 0.5 || self.peak_mem >= 100 << 20,
            Kind::Command => self.cpu_s >= 2.0 || self.peak_mem >= 200 << 20,
            Kind::App => self.cpu_s >= 30.0 || self.peak_mem >= 500 << 20,
        }
    }

    /// The same session without its timeline (for lists).
    pub fn summary(&self) -> Session {
        Session { series: Vec::new(), ..self.clone() }
    }
}

/// What the machine looked like at one tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct MachineTick {
    pub t: u64,
    /// Seconds since the previous tick.
    pub dt: f64,
    pub cores: u32,
    /// Cores busy on the whole Mac (from host CPU counters, so it includes root processes).
    pub busy: f64,
    /// Memory pressure: 0 normal, 1 warning, 2 critical (see `system::pressure_level`).
    pub pressure: u8,
    /// Memory in use on the whole Mac (app + wired + compressed), in bytes.
    pub used: u64,
}

impl MachineTick {
    pub fn saturated(&self) -> bool {
        self.cores > 0 && self.busy >= self.cores as f64 * SATURATED
    }
}

/// A session being recorded, plus what is needed to keep adding to it.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Open {
    pub s: Session,
    /// Processes seen in it, by (pid, start).
    seen: HashSet<(i32, u64)>,
    /// Sum of memory × seconds, for the average.
    mem_area: f64,
    others: HashMap<String, (Kind, f64)>,
    #[serde(default)]
    holders: HashMap<String, (Kind, f64)>,
    /// For agent and command sessions: the root process (pid, start).
    root: Option<(i32, u64)>,
}

/// Keeps every open session and closes them when their processes are gone.
#[derive(Default)]
pub struct Recorder {
    open: HashMap<String, Open>,
    /// Command roots stay roots even after the shell that started them exits.
    roots: HashSet<(i32, u64)>,
    closed: Vec<Session>,
    /// Saved sessions to pick up on the next tick (see `restore`).
    pending: Vec<Open>,
}

/// Names of shells, so the first program a shell starts is a command.
pub fn is_shell(name: &str) -> bool {
    const SHELLS: [&str; 10] = ["sh", "bash", "zsh", "fish", "dash", "ksh", "tcsh", "csh", "nu", "pwsh"];
    let n = name.trim_start_matches('-');
    SHELLS.contains(&n)
}

/// A short, safe name for a command line: the program and its first words, without
/// flags, flag values or anything that looks like a secret. "cargo test -p prism" → "cargo test".
pub fn command_label(args: &str, fallback: &str) -> String {
    const INTERPRETERS: [&str; 10] = ["node", "bun", "deno", "python", "python3", "ruby", "perl", "php", "java", "tsx"];
    let base = |tok: &str| -> String {
        let file = tok.rsplit('/').next().unwrap_or(tok);
        file.to_string()
    };
    let mut toks = args.split_whitespace();
    let Some(first) = toks.next() else { return fallback.to_string() };
    let mut words = vec![base(first)];
    let mut skip_value = false;
    for tok in toks {
        if words.len() >= 3 {
            break;
        }
        if tok.starts_with('-') {
            // "-p prism", "--password hunter2": the next word may be the flag's value,
            // and values can be secrets, so it is never part of the name.
            skip_value = !tok.contains('=');
            continue;
        }
        if std::mem::take(&mut skip_value) || tok.contains('=') || tok.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ':') {
            continue;
        }
        // An interpreter is named by its script: "node …/vitest.mjs run" → "vitest run".
        let interp = INTERPRETERS.iter().any(|i| words[0] == *i || words[0].starts_with(&format!("{i}3.")));
        if words.len() == 1 && interp {
            let file = base(tok);
            let stem = file.split('.').next().unwrap_or(&file).to_string();
            words[0] = if ["index", "cli", "main", "bin"].contains(&stem.as_str()) {
                tok.split('/').rev().nth(1).filter(|d| !d.is_empty()).unwrap_or(&stem).to_string()
            } else {
                stem
            };
            continue;
        }
        if tok.len() > 32 || tok.contains('/') || tok.contains('\'') || tok.contains('"') {
            continue;
        }
        words.push(tok.to_string());
    }
    let out: String = words.join(" ").chars().take(48).collect();
    if out.is_empty() { fallback.to_string() } else { out }
}

/// A stable fingerprint of a command line: its words and flag names, without paths,
/// numbers or flag values (those change between runs of the same command). Hashed, so
/// nothing from the command line is stored.
pub fn command_sig(args: &str) -> String {
    let words: Vec<&str> = args
        .split_whitespace()
        .skip(1)
        .map(|t| t.split('=').next().unwrap_or(t))
        .filter(|t| !t.contains('/') && !t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ':'))
        .collect();
    // FNV-1a: stable across Rust versions, unlike std's hasher.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in words.join(" ").bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

impl Recorder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Continue recording sessions saved by a previous run (see `checkpoint`). Sessions
    /// whose processes are gone are closed at the last time they were seen.
    pub fn resume(&mut self, saved: Vec<Open>, procs: &[Proc]) {
        let live: HashSet<(i32, u64)> = procs.iter().map(|p| (p.info.pid, p.info.start)).collect();
        let labels: HashSet<(Category, &str)> = procs.iter().map(|p| (p.category, p.label.as_str())).collect();
        for o in saved {
            let alive = match o.root {
                Some(r) => live.contains(&r),
                None => labels.contains(&(o.s.category, o.s.label.as_str())),
            };
            if alive {
                if let Some(r) = o.root
                    && o.s.kind == Kind::Command
                {
                    self.roots.insert(r);
                }
                self.open.insert(o.s.id.clone(), o);
            } else {
                let mut s = o.s;
                s.end = Some(s.last);
                if s.worth_keeping() {
                    self.closed.push(s);
                }
            }
        }
    }

    /// Picks these up on the next tick, once the current processes are known.
    pub fn restore(&mut self, saved: Vec<Open>) {
        self.pending = saved;
    }

    /// Everything still open, to save so a restart can pick it up.
    pub fn checkpoint(&self) -> Vec<Open> {
        self.open.values().cloned().collect()
    }

    /// Sessions that ended since the last call.
    pub fn take_closed(&mut self) -> Vec<Session> {
        std::mem::take(&mut self.closed)
    }

    /// Open sessions (with their timelines).
    pub fn live(&self) -> impl Iterator<Item = &Session> {
        self.open.values().map(|o| &o.s)
    }

    pub fn get(&self, id: &str) -> Option<&Session> {
        self.open.get(id).map(|o| &o.s)
    }

    /// Finds the command each process belongs to: the highest non-shell process whose
    /// parent is a shell, below any agent. Returns pid → root pid.
    fn command_roots(&mut self, procs: &[Proc]) -> HashMap<i32, i32> {
        let by_pid: HashMap<i32, &Proc> = procs.iter().map(|p| (p.info.pid, p)).collect();
        let mut out = HashMap::new();
        for p in procs {
            let mut cur = p;
            let mut root = None;
            for _ in 0..64 {
                if cur.category == Category::Agent {
                    break;
                }
                let key = (cur.info.pid, cur.info.start);
                let parent = by_pid.get(&cur.info.ppid).copied();
                let started_by_shell = parent.is_some_and(|q| is_shell(&q.info.name));
                if self.roots.contains(&key) || (!is_shell(&cur.info.name) && started_by_shell) {
                    root = Some(cur);
                }
                match parent {
                    Some(q) if cur.info.ppid > 1 => cur = q,
                    _ => break,
                }
            }
            if let Some(r) = root {
                self.roots.insert((r.info.pid, r.info.start));
                out.insert(p.info.pid, r.info.pid);
            }
        }
        out
    }

    /// Add one tick. `label` names a command from its root process (the collector
    /// reads the command line; tests pass a closure).
    pub fn observe(&mut self, m: MachineTick, procs: &[Proc], label: &mut dyn FnMut(&Proc) -> (String, String)) {
        if !self.pending.is_empty() {
            let saved = std::mem::take(&mut self.pending);
            self.resume(saved, procs);
        }
        let by_pid: HashMap<i32, &Proc> = procs.iter().map(|p| (p.info.pid, p)).collect();
        let roots = self.command_roots(procs);

        // Members of each session this tick.
        let mut members: BTreeMap<String, Vec<&Proc>> = BTreeMap::new();
        let mut fresh: HashMap<String, Session> = HashMap::new();
        // Each process's most specific session (its command, else its agent, else its app),
        // so competitors are counted once and never hidden inside a bigger session.
        let mut leaf_cores: HashMap<String, f64> = HashMap::new();
        let mut leaf_mem: HashMap<String, u64> = HashMap::new();
        for p in procs {
            let mut in_tree = false;
            let mut leaf: Option<String> = None;
            // An agent started by another agent is its own session (linked to the outer one).
            if p.category != Category::Agent
                && let Some(a) = p.agent.and_then(|a| by_pid.get(&a))
            {
                let id = format!("agent-{}-{}", a.info.pid, a.info.start);
                members.entry(id.clone()).or_default().push(p);
                leaf = Some(id.clone());
                fresh.entry(id.clone()).or_insert_with(|| new_session(id, Kind::Agent, a, a.label.clone(), None));
                in_tree = true;
            }
            if p.category == Category::Agent {
                let id = format!("agent-{}-{}", p.info.pid, p.info.start);
                members.entry(id.clone()).or_default().push(p);
                leaf = Some(id.clone());
                let outer = p.agent.and_then(|a| by_pid.get(&a)).map(|a| format!("agent-{}-{}", a.info.pid, a.info.start));
                let s = fresh.entry(id.clone()).or_insert_with(|| new_session(id, Kind::Agent, p, p.label.clone(), None));
                s.parent = outer;
                in_tree = true;
            }
            if let Some(r) = roots.get(&p.info.pid).and_then(|r| by_pid.get(r)) {
                let id = format!("command-{}-{}", r.info.pid, r.info.start);
                members.entry(id.clone()).or_default().push(p);
                leaf = Some(id.clone());
                if !fresh.contains_key(&id) && !self.open.contains_key(&id) {
                    let parent = r.agent.and_then(|a| by_pid.get(&a)).map(|a| format!("agent-{}-{}", a.info.pid, a.info.start));
                    let (name, sig) = label(r);
                    let mut s = new_session(id.clone(), Kind::Command, r, name, parent);
                    s.sig = sig;
                    fresh.insert(id, s);
                }
                in_tree = true;
            }
            if !in_tree && p.category != Category::System {
                let id = format!("app-{}-{}", category_key(p.category), p.label);
                members.entry(id.clone()).or_default().push(p);
                leaf = Some(id.clone());
                fresh.entry(id.clone()).or_insert_with(|| {
                    let mut s = new_session(id, Kind::App, p, p.label.clone(), None);
                    s.pid = None;
                    s
                });
            } else if !in_tree {
                // The system still competes for the CPU; it is just never recorded.
                members.entry("system".into()).or_default().push(p);
            }
            let leaf = leaf.unwrap_or_else(|| "system".into());
            *leaf_mem.entry(leaf.clone()).or_default() += p.info.mem;
            *leaf_cores.entry(leaf).or_default() += p.info.cores;
        }

        // Who used the CPU this tick, by most specific session: (id, name, kind, parent, cores).
        let saturated = m.saturated();
        let mut top: Vec<(String, String, Kind, Option<String>, f64)> = Vec::new();
        if saturated {
            for (id, &cores) in &leaf_cores {
                if cores < 0.05 {
                    continue;
                }
                match self.open.get(id).map(|o| &o.s).or(fresh.get(id)) {
                    Some(s) => top.push((id.clone(), display(s), s.kind, s.parent.clone(), cores)),
                    None => top.push((id.clone(), "macOS".to_string(), Kind::App, None, cores)),
                }
            }
        }

        // Who held memory this tick while memory was under pressure, the same way.
        let tight = m.pressure >= 1;
        let mut holders: Vec<(String, String, Kind, Option<String>, u64)> = Vec::new();
        if tight {
            for (id, &mem) in &leaf_mem {
                if mem < 50 << 20 {
                    continue;
                }
                match self.open.get(id).map(|o| &o.s).or(fresh.get(id)) {
                    Some(s) => holders.push((id.clone(), display(s), s.kind, s.parent.clone(), mem)),
                    None => holders.push((id.clone(), "macOS".to_string(), Kind::App, None, mem)),
                }
            }
        }

        for (id, ps) in &members {
            if id == "system" {
                continue;
            }
            let o = match self.open.get_mut(id) {
                Some(o) => o,
                None => {
                    let s = fresh.remove(id).expect("every member has a session");
                    let root = (s.kind != Kind::App).then(|| (s.pid.unwrap_or(0), s.start));
                    self.open.entry(id.clone()).or_insert(Open { s, root, ..Default::default() })
                }
            };
            // No session can use more cores than the Mac has; a bad counter must not
            // turn into hours of CPU.
            let cores: f64 = ps.iter().map(|p| p.info.cores).sum::<f64>().min(if m.cores > 0 { m.cores as f64 } else { f64::MAX });
            let mem: u64 = ps.iter().map(|p| p.info.mem).sum();
            let s = &mut o.s;
            if s.kind == Kind::App {
                s.start = s.start.min(ps.iter().map(|p| p.info.start).min().unwrap_or(s.start));
            }
            s.last = m.t;
            s.observed += m.dt;
            s.cpu_s += cores * m.dt;
            s.peak_cores = s.peak_cores.max(cores);
            s.peak_mem = s.peak_mem.max(mem);
            o.mem_area += mem as f64 * m.dt;
            s.avg_mem = if s.observed > 0.0 { (o.mem_area / s.observed) as u64 } else { mem };
            for p in ps {
                o.seen.insert((p.info.pid, p.info.start));
            }
            s.procs = o.seen.len() as u32;
            s.peak_procs = s.peak_procs.max(ps.len() as u32);
            if tight {
                s.tight_s += m.dt;
                s.own_tight += mem as f64 * m.dt;
                s.mac_tight += m.used.max(mem) as f64 * m.dt;
                for (hid, name, kind, parent, b) in &holders {
                    if hid == id || parent.as_deref() == Some(id.as_str()) {
                        continue;
                    }
                    let e = o.holders.entry(name.clone()).or_insert((*kind, 0.0));
                    e.1 += *b as f64 * m.dt;
                }
                let mut v: Vec<Holder> = o.holders.iter().map(|(l, (k, b))| Holder { label: l.clone(), kind: *k, mem_s: b.round() }).collect();
                v.sort_by(|a, b| b.mem_s.total_cmp(&a.mem_s));
                v.truncate(5);
                s.holders = v;
            }
            if saturated {
                s.busy_s += m.dt;
                s.own_busy += cores * m.dt;
                s.mac_busy += m.busy * m.dt;
                // Others: everything that is not this session or work it started.
                for (oid, name, kind, parent, c) in &top {
                    if oid == id || parent.as_deref() == Some(id.as_str()) {
                        continue;
                    }
                    let e = o.others.entry(name.clone()).or_insert((*kind, 0.0));
                    e.1 += c * m.dt;
                }
                let mut v: Vec<Other> = o.others.iter().map(|(l, (k, c))| Other { label: l.clone(), kind: *k, cpu_s: round(*c) }).collect();
                v.sort_by(|a, b| b.cpu_s.total_cmp(&a.cpu_s));
                v.truncate(5);
                s.others = v;
            }
            push_sample(&mut s.series, Sample { t: m.t, c: round(cores), m: mem, b: round(m.busy) });
        }

        // Sessions with no processes left have ended.
        let gone: Vec<String> = self.open.keys().filter(|id| !members.contains_key(*id)).cloned().collect();
        for id in gone {
            if let Some(o) = self.open.remove(&id) {
                if let Some(r) = o.root {
                    self.roots.remove(&r);
                }
                let mut s = o.s;
                s.end = Some(s.last.max(m.t.saturating_sub(m.dt as u64)));
                s.cpu_s = round(s.cpu_s);
                if s.worth_keeping() {
                    self.closed.push(s);
                }
            }
        }
        // Forget roots that are no longer running.
        let live: HashSet<(i32, u64)> = procs.iter().map(|p| (p.info.pid, p.info.start)).collect();
        self.roots.retain(|r| live.contains(r));
    }
}

fn new_session(id: String, kind: Kind, root: &Proc, label: String, parent: Option<String>) -> Session {
    Session {
        id,
        kind,
        label,
        category: root.category,
        project: root.project.clone(),
        host: root.app.clone(),
        parent,
        pid: Some(root.info.pid),
        start: root.info.start,
        ..Default::default()
    }
}

fn display(s: &Session) -> String {
    match (&s.kind, &s.project) {
        (Kind::App, _) | (_, None) => s.label.clone(),
        (_, Some(p)) => format!("{} · {p}", s.label),
    }
}

fn category_key(c: Category) -> String {
    serde_json::to_value(c).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

/// Appends a point; past MAX_POINTS, merges neighbours so the whole life still fits.
fn push_sample(series: &mut Vec<Sample>, p: Sample) {
    series.push(p);
    if series.len() > MAX_POINTS {
        let merged: Vec<Sample> = series
            .chunks(2)
            .map(|c| {
                let n = c.len() as f64;
                Sample {
                    t: c[0].t,
                    c: round(c.iter().map(|x| x.c).sum::<f64>() / n),
                    m: c.iter().map(|x| x.m).max().unwrap_or(0),
                    b: round(c.iter().map(|x| x.b).sum::<f64>() / n),
                }
            })
            .collect();
        *series = merged;
    }
}

fn round(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

// ---- judging a session ---------------------------------------------------------

/// What runs of the same work usually cost (medians of earlier runs).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Usual {
    pub runs: usize,
    pub cpu_s: f64,
    pub peak_mem: u64,
    pub duration: f64,
}

impl Usual {
    /// Medians of earlier runs; None with fewer than 3, which is too few to compare with.
    pub fn of(runs: &[(f64, u64, f64)]) -> Option<Usual> {
        if runs.len() < 3 {
            return None;
        }
        let med = |mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            let n = v.len();
            if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
        };
        Some(Usual {
            runs: runs.len(),
            cpu_s: med(runs.iter().map(|r| r.0).collect()),
            peak_mem: med(runs.iter().map(|r| r.1 as f64).collect()) as u64,
            duration: med(runs.iter().map(|r| r.2).collect()),
        })
    }
}

/// Plain-language flags: slowed by a busy Mac, heavier or slower than usual, growing memory,
/// or keeping cores busy for a long time.
pub fn assess(s: &Session, usual: Option<&Usual>) -> Vec<Flag> {
    let mut f = Vec::new();
    let flag = |id: &str, level: &str, text: String| Flag { id: id.into(), level: level.into(), text };
    let busy = s.busy_share();
    let finished_or_long = !s.running() || s.observed >= 60.0;

    if s.observed >= 10.0 && busy >= 0.25 && finished_or_long && s.cause_share() >= 0.5 {
        f.push(flag(
            "cause",
            if busy >= 0.5 { "high" } else { "medium" },
            format!(
                "It kept the Mac's CPU saturated: {:.0}% of the busy CPU was this run, so other work ran slower while it did.",
                s.cause_share() * 100.0
            ),
        ));
    } else if s.observed >= 10.0 && busy >= 0.25 && finished_or_long && s.own_busy / s.busy_s.max(1e-9) >= 0.1 {
        // Only work that needed the CPU is slowed by a busy one (a `sleep` is not).
        let names: Vec<String> = s.others.iter().filter(|o| o.cpu_s >= 1.0).take(3).map(|o| format!("{} ({})", o.label, core_time(o.cpu_s))).collect();
        let who = if names.is_empty() { String::new() } else { format!(" Busiest at the same time: {}.", names.join(", ")) };
        f.push(flag(
            "slowed",
            if busy >= 0.5 { "high" } else { "medium" },
            format!("The Mac's CPU was saturated for {:.0}% of this run, so it likely ran slower than it could.{who}", busy * 100.0),
        ));
    }
    let tight = s.tight_s / s.observed.max(1.0);
    if s.observed >= 20.0 && tight >= 0.25 {
        let held = s.own_tight / s.tight_s.max(1e-9);
        if s.squeeze_share() >= 0.2 && held >= (1u64 << 30) as f64 {
            // It was one of the reasons for the pressure, whatever kind of session it is.
            f.push(flag(
                "squeeze",
                if s.squeeze_share() >= 0.4 { "high" } else { "medium" },
                format!(
                    "It held {} on average while memory was under pressure ({:.0}% of this run): {:.0}% of the memory in use, so it was a main reason macOS compressed and swapped.",
                    bytes(held as u64),
                    tight * 100.0,
                    s.squeeze_share() * 100.0
                ),
            ));
        } else if s.kind == Kind::Command {
            // Only work that ends can be said to have been slowed by it; a long-running app
            // or agent would carry the same note as every other one.
            let names: Vec<String> = s
                .holders
                .iter()
                .take(3)
                .map(|h| format!("{} ({})", h.label, bytes((h.mem_s / s.tight_s.max(1e-9)) as u64)))
                .collect();
            let who = if names.is_empty() { String::new() } else { format!(" Holding the most memory at the time: {}.", names.join(", ")) };
            f.push(flag(
                "memory",
                "medium",
                format!("Memory was under pressure for {:.0}% of this run, so macOS was compressing or swapping.{who}", tight * 100.0),
            ));
        }
    }
    // Only commands repeat the same work; an AI session or an app's run depends on what you do.
    if let Some(u) = usual.filter(|_| s.kind == Kind::Command) {
        // A usual of almost nothing says nothing (and would make every run look huge).
        if u.cpu_s >= 0.5 && s.cpu_s > u.cpu_s * 2.0 && s.cpu_s - u.cpu_s >= 5.0 {
            f.push(flag(
                "heavier",
                if s.cpu_s > u.cpu_s * 4.0 { "high" } else { "medium" },
                format!("Used {:.1}× its usual CPU: {} against {} over {} earlier runs.", s.cpu_s / u.cpu_s.max(0.01), core_time(s.cpu_s), core_time(u.cpu_s), u.runs),
            ));
        }
        if s.peak_mem as f64 > u.peak_mem as f64 * 2.0 && s.peak_mem.saturating_sub(u.peak_mem) >= 200 << 20 {
            f.push(flag("bigger", "medium", format!("Peaked at {} of memory; it usually peaks at {}.", bytes(s.peak_mem), bytes(u.peak_mem))));
        }
        if !s.running() && u.duration >= 1.0 && s.duration() > u.duration * 1.5 && s.duration() - u.duration >= 5.0 {
            let why = if busy >= 0.25 && s.cause_share() < 0.5 {
                "The Mac was busy with other work, which likely slowed it down."
            } else {
                "The Mac was not busy, so the work itself got slower or bigger."
            };
            f.push(flag("slower", "medium", format!("Took {:.1}× longer than usual ({} against {}). {why}", s.duration() / u.duration.max(1.0), dur(s.duration()), dur(u.duration))));
        }
    }
    if s.observed >= 600.0 && s.series.len() >= 8 {
        let q = s.series.len() / 4;
        let avg = |pts: &[Sample]| pts.iter().map(|p| p.m as f64).sum::<f64>() / pts.len().max(1) as f64;
        let (first, last) = (avg(&s.series[..q]), avg(&s.series[s.series.len() - q..]));
        if last >= first * 1.8 && last - first >= (300u64 << 20) as f64 {
            f.push(flag("leak", "medium", format!("Memory kept growing, from {} to {}. It may be leaking.", bytes(first as u64), bytes(last as u64))));
        }
    }
    if s.observed >= 300.0 && s.avg_cores() >= 2.0 {
        f.push(flag("hog", if s.avg_cores() >= 4.0 { "high" } else { "low" }, format!("Kept {:.1} cores busy on average for {}.", s.avg_cores(), dur(s.observed))));
    }
    f
}

/// "12 core-sec", "4.2 core-min", "1.3 core-h".
pub fn core_time(cpu_s: f64) -> String {
    if cpu_s < 90.0 {
        format!("{cpu_s:.0} core-sec")
    } else if cpu_s < 5400.0 {
        format!("{:.1} core-min", cpu_s / 60.0)
    } else {
        format!("{:.1} core-h", cpu_s / 3600.0)
    }
}

fn bytes(b: u64) -> String {
    let mb = b as f64 / (1u64 << 20) as f64;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") }
}

fn dur(s: f64) -> String {
    if s < 90.0 {
        format!("{s:.0} s")
    } else if s < 5400.0 {
        format!("{:.0} min", s / 60.0)
    } else {
        format!("{:.1} h", s / 3600.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampler::ProcInfo;

    fn proc(pid: i32, ppid: i32, name: &str, category: Category, label: &str, cores: f64, mem: u64) -> Proc {
        Proc {
            info: ProcInfo {
                pid,
                ppid,
                uid: 501,
                name: name.into(),
                path: format!("/x/{name}"),
                start: 1000 + pid as u64,
                cpu_ns: 0,
                mem,
                resident: mem,
                cores,
                readable: true,
            },
            category,
            label: label.into(),
            app: None,
            agent: None,
            project: None,
            orphan: false,
        }
    }

    fn tick(t: u64, busy: f64) -> MachineTick {
        MachineTick { t, dt: 2.0, cores: 10, busy, pressure: 0, used: 8 << 30 }
    }

    fn name_of(p: &Proc) -> (String, String) {
        (p.info.name.clone(), String::new())
    }

    /// Terminal → zsh → pnpm → sh → node (a test runner with a helper shell in between).
    fn terminal_tree(node_cores: f64) -> Vec<Proc> {
        vec![
            proc(10, 1, "Warp", Category::App, "Warp", 0.1, 300 << 20),
            proc(11, 10, "-zsh", Category::Unclassified, "zsh", 0.0, 5 << 20),
            proc(12, 11, "pnpm", Category::Devtool, "pnpm", 0.1, 80 << 20),
            proc(13, 12, "sh", Category::Unclassified, "sh", 0.0, 2 << 20),
            proc(14, 13, "node", Category::Devtool, "Test runners", node_cores, 400 << 20),
        ]
    }

    #[test]
    fn a_command_is_everything_under_the_first_program_a_shell_started() {
        let mut r = Recorder::new();
        let procs = terminal_tree(2.0);
        let roots = r.command_roots(&procs);
        assert_eq!(roots.get(&14), Some(&12), "the runner belongs to pnpm, not to the sh between them");
        assert_eq!(roots.get(&13), Some(&12));
        assert_eq!(roots.get(&12), Some(&12));
        assert_eq!(roots.get(&11), None, "the interactive shell is not a command");
        assert_eq!(roots.get(&10), None, "the terminal app is not a command");
    }

    #[test]
    fn commands_an_agent_runs_are_their_own_sessions_inside_the_agent() {
        let mut agent = proc(20, 11, "claude", Category::Agent, "Claude Code", 0.2, 300 << 20);
        agent.project = Some("shop".into());
        let mut sh = proc(21, 20, "zsh", Category::Unclassified, "zsh", 0.0, 2 << 20);
        sh.agent = Some(20);
        let mut cargo = proc(22, 21, "cargo", Category::Devtool, "cargo", 3.0, 500 << 20);
        cargo.agent = Some(20);
        let procs = vec![proc(11, 1, "-zsh", Category::Unclassified, "zsh", 0.0, 1), agent, sh, cargo];
        let mut r = Recorder::new();
        r.observe(tick(100, 1.0), &procs, &mut name_of);
        let a = r.get("agent-20-1020").expect("agent session");
        assert!((a.cpu_s - 2.0 * 3.2).abs() < 0.01, "agent counts everything it started: {}", a.cpu_s);
        let c = r.get("command-22-1022").expect("command session");
        assert_eq!(c.parent.as_deref(), Some("agent-20-1020"));
        assert_eq!(c.label, "cargo");
        assert!(r.get("command-20-1020").is_none(), "an agent is never a command");
    }

    #[test]
    fn an_agent_started_by_another_agent_is_its_own_session() {
        let outer = proc(70, 1, "claude", Category::Agent, "Claude Code", 0.1, 100 << 20);
        let mut inner = proc(71, 70, "claude", Category::Agent, "Claude Code", 0.2, 100 << 20);
        inner.agent = Some(70);
        let mut tool = proc(72, 71, "node", Category::Devtool, "mcp", 1.0, 50 << 20);
        tool.agent = Some(71);
        let mut r = Recorder::new();
        r.observe(tick(100, 1.0), &[outer, inner, tool], &mut name_of);
        let o = r.get("agent-70-1070").unwrap();
        let i = r.get("agent-71-1071").unwrap();
        assert!((o.cpu_s - 0.2).abs() < 1e-9, "the outer agent only counts itself: {}", o.cpu_s);
        assert!((i.cpu_s - 2.4).abs() < 1e-9, "the inner agent counts what it started: {}", i.cpu_s);
        assert_eq!(i.parent.as_deref(), Some("agent-70-1070"));
    }

    #[test]
    fn a_session_records_its_whole_life_and_closes_when_its_processes_are_gone() {
        let mut r = Recorder::new();
        for (i, cores) in [1.0, 3.0, 2.0].iter().enumerate() {
            r.observe(tick(100 + i as u64 * 2, 4.0), &terminal_tree(*cores), &mut name_of);
        }
        assert!(r.take_closed().is_empty());
        // pnpm finished: only the terminal and its shell are left.
        let rest = terminal_tree(0.0)[..2].to_vec();
        r.observe(tick(106, 1.0), &rest, &mut name_of);
        let closed = r.take_closed();
        assert_eq!(closed.len(), 1, "{closed:?}");
        let s = &closed[0];
        assert_eq!(s.kind, Kind::Command);
        assert_eq!(s.label, "pnpm");
        assert_eq!(s.end, Some(104));
        assert!((s.cpu_s - 2.0 * (1.1 + 3.1 + 2.1)).abs() < 0.05, "{}", s.cpu_s);
        assert!((s.peak_cores - 3.1).abs() < 1e-9);
        assert_eq!(s.peak_mem, (80 << 20) + (2 << 20) + (400 << 20));
        assert_eq!(s.procs, 3);
        assert_eq!(s.series.len(), 3);
        assert_eq!(s.busy_s, 0.0, "the Mac was never saturated");
    }

    #[test]
    fn a_bad_cpu_counter_cannot_add_more_cores_than_the_mac_has() {
        let mut r = Recorder::new();
        r.observe(tick(100, 4.0), &terminal_tree(50_000.0), &mut name_of);
        let s = r.get("command-12-1012").unwrap();
        assert_eq!(s.peak_cores, 10.0);
        assert!((s.cpu_s - 20.0).abs() < 1e-9, "{}", s.cpu_s);
    }

    #[test]
    fn tiny_commands_are_not_kept() {
        let mut r = Recorder::new();
        let mut procs = terminal_tree(0.0)[..2].to_vec();
        procs.push(proc(30, 11, "git", Category::Unclassified, "git", 0.05, 10 << 20));
        r.observe(tick(100, 1.0), &procs, &mut name_of);
        r.observe(tick(102, 1.0), &procs[..2], &mut name_of);
        assert!(r.take_closed().is_empty());
    }

    #[test]
    fn a_saturated_mac_is_recorded_with_who_else_was_using_it() {
        let mut r = Recorder::new();
        let mut procs = terminal_tree(1.0);
        procs.push(proc(40, 1, "com.docker.virtualization", Category::Vm, "Docker", 7.0, 4 << 30));
        procs.push(proc(41, 1, "WindowServer", Category::System, "macOS", 1.0, 1 << 30));
        for i in 0..10 {
            r.observe(tick(100 + i * 2, 9.5), &procs, &mut name_of);
        }
        let s = r.get("command-12-1012").unwrap();
        assert_eq!(s.busy_s, 20.0);
        assert_eq!(s.others[0].label, "Docker", "{:?}", s.others);
        assert!((s.others[0].cpu_s - 140.0).abs() < 0.1);
        assert!(s.others.iter().any(|o| o.label == "macOS"));
        assert!(!s.others.iter().any(|o| o.label == "pnpm"), "a session never competes with itself");
        // Close it and judge it.
        r.observe(tick(122, 2.0), &procs[..2], &mut name_of);
        let s = r.take_closed().into_iter().find(|s| s.label == "pnpm").unwrap();
        let flags = assess(&s, None);
        let slowed = flags.iter().find(|f| f.id == "slowed").expect("slowed flag");
        assert_eq!(slowed.level, "high");
        assert!(slowed.text.contains("Docker"), "{}", slowed.text);
    }

    /// An agent session running two commands: a hog on 8 cores and a small job on 1.
    fn agent_with_hog() -> Vec<Proc> {
        let agent = proc(80, 1, "claude", Category::Agent, "Claude Code", 0.2, 300 << 20);
        let mut sh1 = proc(81, 80, "zsh", Category::Unclassified, "zsh", 0.0, 1 << 20);
        let mut hog = proc(82, 81, "render-job", Category::Devtool, "render-job", 8.0, 50 << 20);
        let mut sh2 = proc(83, 80, "zsh", Category::Unclassified, "zsh", 0.0, 1 << 20);
        let mut job = proc(84, 83, "cargo", Category::Devtool, "cargo", 1.0, 300 << 20);
        for p in [&mut sh1, &mut hog, &mut sh2, &mut job] {
            p.agent = Some(80);
        }
        vec![agent, sh1, hog, sh2, job]
    }

    #[test]
    fn competitors_are_named_at_the_most_specific_level() {
        let mut r = Recorder::new();
        for i in 0..8 {
            r.observe(tick(100 + i * 2, 9.6), &agent_with_hog(), &mut name_of);
        }
        let job = r.get("command-84-1084").unwrap();
        assert_eq!(job.others[0].label, "render-job", "the hog in the same agent session is named: {:?}", job.others);
        assert!((job.others[0].cpu_s - 128.0).abs() < 0.1);
        let agent_own = job.others.iter().find(|o| o.label == "Claude Code").expect("the agent itself, without its commands");
        assert!((agent_own.cpu_s - 3.2).abs() < 0.1, "{agent_own:?}");
        let agent = r.get("agent-80-1080").unwrap();
        assert!(agent.others.iter().all(|o| o.label != "render-job" && o.label != "cargo"), "an agent never competes with its own commands: {:?}", agent.others);
    }

    #[test]
    fn the_session_saturating_the_mac_is_called_the_cause_not_a_victim() {
        let mut r = Recorder::new();
        for i in 0..8 {
            r.observe(tick(100 + i * 2, 9.6), &agent_with_hog(), &mut name_of);
        }
        r.observe(tick(118, 1.0), &[], &mut name_of);
        let closed = r.take_closed();
        let hog = closed.iter().find(|s| s.label == "render-job").unwrap();
        let job = closed.iter().find(|s| s.label == "cargo").unwrap();
        let hog_flags: Vec<String> = assess(hog, None).into_iter().map(|f| f.id).collect();
        let job_flags = assess(job, None);
        assert_eq!(hog_flags, vec!["cause"], "the hog caused the saturation");
        let slowed = job_flags.iter().find(|f| f.id == "slowed").expect("the small job was slowed");
        assert!(slowed.text.contains("render-job"), "{}", slowed.text);
    }

    #[test]
    fn fingerprints_tell_different_runs_of_a_tool_apart_but_not_changing_details() {
        assert_ne!(command_sig("cargo build --release -p prism"), command_sig("cargo build -p prism-core"));
        assert_eq!(command_sig("vite --port 5173"), command_sig("vite --port=5174"));
        assert_eq!(command_sig("node /tmp/a/x.js run"), command_sig("node /tmp/b/x.js run"));
        assert_eq!(command_sig("pnpm test"), command_sig("/opt/homebrew/bin/pnpm test"));
        assert_eq!(command_sig("pnpm test").len(), 16);
    }

    #[test]
    fn only_commands_are_compared_with_their_usual_runs() {
        let usual = Usual { runs: 5, cpu_s: 5.0, peak_mem: 100 << 20, duration: 10.0 };
        let long = Session { observed: 80.0, cpu_s: 60.0, peak_mem: 900 << 20, start: 0, end: Some(80), last: 80, ..Default::default() };
        assert!(!assess(&Session { kind: Kind::Command, ..long.clone() }, Some(&usual)).is_empty());
        assert!(assess(&Session { kind: Kind::Agent, ..long.clone() }, Some(&usual)).is_empty(), "an AI session's length is the task's");
        assert!(assess(&Session { kind: Kind::App, ..long }, Some(&usual)).is_empty());
    }

    #[test]
    fn idle_work_is_not_slowed_by_a_busy_mac() {
        let idle = Session { observed: 60.0, busy_s: 60.0, own_busy: 0.0, mac_busy: 600.0, end: Some(60), last: 60, ..Default::default() };
        assert!(assess(&idle, None).is_empty(), "a sleep on a busy Mac lost nothing");
        let worker = Session { own_busy: 30.0, ..idle };
        assert!(assess(&worker, None).iter().any(|f| f.id == "slowed"));
        let sleep_in_agent = Session { kind: Kind::Command, parent: Some("agent-1-1".into()), observed: 40.0, ..Default::default() };
        assert!(!sleep_in_agent.worth_keeping(), "an agent's `sleep 40` costs nothing worth keeping");
    }

    #[test]
    fn apps_are_sessions_from_launch_to_quit() {
        let mut r = Recorder::new();
        let chrome = vec![
            proc(50, 1, "Google Chrome", Category::App, "Chrome", 0.5, 400 << 20),
            proc(51, 50, "Google Chrome Helper", Category::App, "Chrome", 0.5, 300 << 20),
        ];
        for i in 0..40 {
            r.observe(tick(100 + i * 2, 1.0), &chrome, &mut name_of);
        }
        let s = r.get("app-app-Chrome").unwrap();
        assert_eq!(s.kind, Kind::App);
        assert_eq!(s.start, 1050);
        assert_eq!(s.peak_procs, 2);
        r.observe(tick(200, 1.0), &[], &mut name_of);
        let closed = r.take_closed();
        assert_eq!(closed.len(), 1);
        assert!(closed[0].peak_mem >= 500 << 20);
    }

    #[test]
    fn a_command_stays_itself_after_its_shell_exits() {
        let mut r = Recorder::new();
        r.observe(tick(100, 1.0), &terminal_tree(2.0), &mut name_of);
        // The terminal tab was closed; pnpm was re-parented to launchd and keeps running.
        let mut procs = terminal_tree(2.0)[2..].to_vec();
        procs[0].info.ppid = 1;
        r.observe(tick(102, 1.0), &procs, &mut name_of);
        let s = r.get("command-12-1012").expect("still the same command");
        assert_eq!(s.series.len(), 2);
        assert!(r.take_closed().is_empty());
    }

    #[test]
    fn long_lives_fit_in_a_bounded_timeline() {
        let mut r = Recorder::new();
        let procs = terminal_tree(1.0);
        for i in 0..2000 {
            r.observe(tick(100 + i * 2, 1.0), &procs, &mut name_of);
        }
        let s = r.get("command-12-1012").unwrap();
        assert!(s.series.len() <= MAX_POINTS && s.series.len() >= MAX_POINTS / 2, "{}", s.series.len());
        assert_eq!(s.series[0].t, 100, "the start is kept");
        assert!((s.observed - 4000.0).abs() < 1e-6);
    }

    #[test]
    fn a_restart_continues_running_sessions_and_closes_finished_ones() {
        let mut r = Recorder::new();
        let mut procs = terminal_tree(3.0);
        procs.push(proc(60, 11, "cargo", Category::Devtool, "cargo", 4.0, 300 << 20));
        r.observe(tick(100, 1.0), &procs, &mut name_of);
        let saved: Vec<Open> = serde_json::from_str(&serde_json::to_string(&r.checkpoint()).unwrap()).unwrap();

        // After the restart cargo is gone; pnpm is still running.
        let mut r2 = Recorder::new();
        r2.resume(saved, &terminal_tree(3.0));
        let closed = r2.take_closed();
        assert!(closed.iter().any(|s| s.label == "cargo" && s.end == Some(100)), "{closed:?}");
        r2.observe(tick(102, 1.0), &terminal_tree(3.0), &mut name_of);
        let s = r2.get("command-12-1012").unwrap();
        assert_eq!(s.series.len(), 2, "picked up where it left off");
    }

    #[test]
    fn judged_against_its_own_usual_runs() {
        let usual = Usual::of(&[(4.0, 300 << 20, 30.0), (5.0, 320 << 20, 32.0), (6.0, 310 << 20, 29.0)]).unwrap();
        assert_eq!(usual.cpu_s, 5.0);
        let base = Session { observed: 70.0, start: 0, end: Some(70), last: 70, cpu_s: 5.0, peak_mem: 300 << 20, ..Default::default() };

        let heavy = Session { cpu_s: 25.0, peak_mem: 900 << 20, ..base.clone() };
        let ids: Vec<String> = assess(&heavy, Some(&usual)).into_iter().map(|f| f.id).collect();
        assert!(ids.contains(&"heavier".to_string()) && ids.contains(&"bigger".to_string()), "{ids:?}");

        // Slower on a quiet Mac: the work itself changed.
        let quiet = assess(&base, Some(&usual));
        let slower = quiet.iter().find(|f| f.id == "slower").expect("slower");
        assert!(slower.text.contains("not busy"), "{}", slower.text);
        // Slower on a busy Mac: other work slowed it.
        // Working on one core through 50 s of a saturated Mac.
        let busy = Session { busy_s: 50.0, own_busy: 50.0, mac_busy: 500.0, ..base.clone() };
        let flags = assess(&busy, Some(&usual));
        assert!(flags.iter().any(|f| f.id == "slowed"));
        assert!(flags.iter().find(|f| f.id == "slower").unwrap().text.contains("busy with other work"));

        let normal = Session { end: Some(31), last: 31, ..base };
        assert!(assess(&normal, Some(&usual)).is_empty());
        assert!(Usual::of(&[(1.0, 1, 1.0), (2.0, 2, 2.0)]).is_none(), "two runs are too few");
    }

    #[test]
    fn growing_memory_and_long_cpu_use_are_called_out() {
        let series: Vec<Sample> = (0..40).map(|i| Sample { t: i * 30, c: 2.5, m: (200 + i * 40) << 20, b: 3.0 }).collect();
        let s = Session { kind: Kind::App, observed: 1200.0, cpu_s: 3000.0, series, last: 1200, ..Default::default() };
        let ids: Vec<String> = assess(&s, None).into_iter().map(|f| f.id).collect();
        assert!(ids.contains(&"leak".to_string()), "{ids:?}");
        assert!(ids.contains(&"hog".to_string()), "{ids:?}");
    }

    fn tight(t: u64) -> MachineTick {
        MachineTick { pressure: 1, used: 20 << 30, ..tick(t, 2.0) }
    }

    #[test]
    fn the_memory_note_names_who_held_memory_instead_of_repeating_itself() {
        let mut r = Recorder::new();
        let mut procs = terminal_tree(0.5);
        procs.push(proc(40, 1, "com.docker.sailor", Category::Vm, "Docker", 0.5, 10 << 30));
        procs.push(proc(50, 1, "Google Chrome", Category::App, "Chrome", 0.2, 3 << 30));
        procs.push(proc(51, 1, "Slack", Category::App, "Slack", 0.1, 600 << 20));
        for i in 0..30 {
            r.observe(tight(100 + i * 2), &procs, &mut name_of);
        }
        // pnpm ends; everything else keeps running.
        let rest: Vec<Proc> = procs.iter().filter(|p| ![12, 13, 14].contains(&p.info.pid)).cloned().collect();
        r.observe(tight(160), &rest, &mut name_of);
        let pnpm = r.take_closed().into_iter().find(|s| s.label == "pnpm").expect("pnpm closed");
        let note = assess(&pnpm, None).into_iter().find(|f| f.id == "memory").expect("memory note on the command");
        assert!(note.text.contains("Docker (10.0 GB)") && note.text.contains("Chrome (3.0 GB)"), "{}", note.text);
        assert!(note.text.find("Docker").unwrap() < note.text.find("Chrome").unwrap(), "largest first: {}", note.text);

        // The VM held half the memory in use: it is named as a cause.
        let docker = r.get("app-vm-Docker").unwrap().clone();
        let ids: Vec<String> = assess(&docker, None).into_iter().map(|f| f.id).collect();
        assert_eq!(ids, vec!["squeeze"], "{ids:?}");
        assert!(!docker.holders.iter().any(|h| h.label == "Docker"), "it never holds against itself");

        // Long-running apps that were merely there do not all get the same line.
        for id in ["app-app-Chrome", "app-app-Slack"] {
            let s = r.get(id).unwrap().clone();
            assert!(assess(&s, None).is_empty(), "{id}: {:?}", assess(&s, None));
        }
    }

    #[test]
    fn an_agent_is_not_given_a_memory_note_for_pressure_others_caused() {
        let mut r = Recorder::new();
        let mut procs = vec![proc(80, 1, "claude", Category::Agent, "Claude Code", 0.1, 300 << 20)];
        procs.push(proc(40, 1, "com.docker.sailor", Category::Vm, "Docker", 0.5, 12 << 30));
        for i in 0..30 {
            r.observe(tight(100 + i * 2), &procs, &mut name_of);
        }
        let agent = r.get("agent-80-1080").unwrap().clone();
        assert!((agent.tight_s - 60.0).abs() < 1e-9);
        assert!(assess(&agent, None).is_empty());
        assert_eq!(agent.holders[0].label, "Docker");
    }

    #[test]
    fn command_labels_are_short_and_never_carry_values() {
        assert_eq!(command_label("cargo test -p prism", "x"), "cargo test");
        assert_eq!(command_label("/usr/local/bin/node /Users/me/shop/node_modules/vitest/vitest.mjs run", "x"), "vitest run");
        assert_eq!(command_label("node /Users/me/shop/node_modules/next/dist/bin/next dev", "x"), "next dev");
        assert_eq!(command_label("git commit -m secret-message", "x"), "git commit");
        assert_eq!(command_label("deploy --token=abc123 prod", "x"), "deploy prod");
        assert_eq!(command_label("curl https://user:pass@example.com/x", "x"), "curl");
        assert_eq!(command_label("python3 manage.py runserver", "x"), "manage runserver");
        assert_eq!(command_label("", "fallback"), "fallback");
        assert_eq!(command_label("psql --password hunter2 shop", "x"), "psql shop");
        assert_eq!(command_label("/tmp/bin/e2e-hog --threads 18 --secs 16 --report /tmp/x", "x"), "e2e-hog");
        assert_eq!(command_label("pnpm --filter web dev", "x"), "pnpm dev");
        assert_eq!(command_label("cargo build --release -p prism", "x"), "cargo build");
        assert!(is_shell("-zsh") && is_shell("bash") && !is_shell("zshd"));
    }
}
