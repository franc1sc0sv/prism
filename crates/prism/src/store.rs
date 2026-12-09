//! Tiered history in plain JSON-lines files (readable by people and by Claude).
//!
//! tier 0: one line per sample (every 5 s), kept 1 hour
//! tier 1: one line per minute (averages), kept 7 days
//! tier 2: one line per 15 minutes (averages), kept 90 days
//!
//! Each line holds machine totals plus the top groups (by CPU and by memory). Roughly
//! 1–2 KB per line, so the three tiers stay around 30 MB. Files are trimmed in place once
//! an hour.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use prism_core::snapshot::Snapshot;
use serde::{Deserialize, Serialize};

pub const TIERS: [(u64, u64); 3] = [(0, 3600), (60, 7 * 86400), (900, 90 * 86400)];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Point {
    pub t: u64,
    pub cpu: f64,
    pub mem: u64,
    pub swap: u64,
    /// Compressed memory, in bytes (missing in lines written before it was recorded).
    #[serde(default)]
    pub cmp: u64,
    /// Share of the interval memory was under pressure (0..1): 0 or 1 for one sample, an
    /// average once rolled up. None in lines written before it was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tight: Option<f64>,
    pub disk: u64,
    pub rx: f64,
    pub tx: f64,
    /// Running containers and agent sessions.
    pub ctr: u32,
    pub agents: u32,
    /// Top groups: [category, label, cores, mem]
    pub g: Vec<(String, String, f64, u64)>,
    /// Running containers: [name, image, cores, mem] (missing in older lines).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dk: Vec<(String, String, f64, u64)>,
    /// Memory all running containers use inside Docker's VM, when Docker answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dkm: Option<u64>,
}

/// Groups kept per line: the busiest by CPU plus the biggest by memory, so a group that
/// holds gigabytes while idle is never dropped for one that only uses a little CPU.
const BY_CPU: usize = 16;
const BY_MEM: usize = 12;

fn pick(mut g: Vec<(String, String, f64, u64)>) -> Vec<(String, String, f64, u64)> {
    g.sort_by(|a, b| b.2.total_cmp(&a.2).then(b.3.cmp(&a.3)));
    let mut keep: Vec<_> = g.iter().filter(|x| x.2 >= 0.02).take(BY_CPU).cloned().collect();
    g.sort_by(|a, b| b.3.cmp(&a.3));
    for x in g.into_iter().filter(|x| x.3 >= 128 << 20).take(BY_MEM) {
        if !keep.iter().any(|k| k.0 == x.0 && k.1 == x.1) {
            keep.push(x);
        }
    }
    keep
}

impl Point {
    pub fn from_snapshot(s: &Snapshot) -> Self {
        let g = pick(
            s.groups
                .iter()
                .map(|g| (serde_json::to_value(g.category).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(), g.label.clone(), round(g.cores), g.mem))
                .collect(),
        );
        Point {
            t: s.ts,
            cpu: round(s.cpu.busy),
            mem: s.memory.used,
            swap: s.memory.swap_used,
            cmp: s.memory.compressed,
            tight: Some(if s.memory.pressure >= 1 { 1.0 } else { 0.0 }),
            disk: s.disk.used,
            rx: s.net.rx_rate.round(),
            tx: s.net.tx_rate.round(),
            ctr: s.docker.containers.iter().filter(|c| c.state == "running").count() as u32,
            agents: s.agents.len() as u32,
            g,
            dk: s
                .docker
                .containers
                .iter()
                .filter(|c| c.state == "running")
                .filter_map(|c| Some((c.name.clone(), c.image.clone(), round(c.cores.unwrap_or(0.0)), c.mem?)))
                .filter(|c| c.3 >= 8 << 20 || c.2 >= 0.02)
                .collect(),
            dkm: (s.docker.status == "ok").then_some(s.docker.containers_mem),
        }
    }
}

pub struct Store {
    dir: PathBuf,
    pending: [Vec<Point>; 2],
    last_trim: u64,
}

impl Store {
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Self { dir: dir.to_path_buf(), pending: [Vec::new(), Vec::new()], last_trim: 0 })
    }

    fn file(&self, tier: usize) -> PathBuf {
        self.dir.join(format!("history-{tier}.jsonl"))
    }

    /// Record one sample and roll averages up into the coarser tiers.
    pub fn record(&mut self, p: Point) -> std::io::Result<()> {
        let t = p.t;
        self.append(0, &p)?;
        self.pending[0].push(p);
        // Close a minute when the sample crosses a minute boundary.
        if let Some(first) = self.pending[0].first()
            && t / TIERS[1].0 != first.t / TIERS[1].0
        {
            let batch = std::mem::take(&mut self.pending[0]);
            let avg = average(&batch);
            self.append(1, &avg)?;
            self.pending[1].push(avg);
        }
        if let Some(first) = self.pending[1].first()
            && t / TIERS[2].0 != first.t / TIERS[2].0
        {
            let batch = std::mem::take(&mut self.pending[1]);
            self.append(2, &average(&batch))?;
        }
        if t >= self.last_trim + 3600 {
            self.trim(t)?;
            self.last_trim = t;
        }
        Ok(())
    }

    fn append(&self, tier: usize, p: &Point) -> std::io::Result<()> {
        let mut f = OpenOptions::new().create(true).append(true).open(self.file(tier))?;
        let mut line = serde_json::to_vec(p).map_err(std::io::Error::other)?;
        line.push(b'\n');
        f.write_all(&line)
    }

    /// Drop lines older than each tier's window (rewrite via a temp file + rename).
    fn trim(&self, now: u64) -> std::io::Result<()> {
        for (tier, &(_, keep)) in TIERS.iter().enumerate() {
            let path = self.file(tier);
            let Ok(f) = File::open(&path) else { continue };
            let cutoff = now.saturating_sub(keep);
            let kept: Vec<String> = BufReader::new(f)
                .lines()
                .map_while(Result::ok)
                .filter(|l| line_time(l).is_some_and(|t| t >= cutoff))
                .collect();
            let tmp = path.with_extension("tmp");
            let mut out = File::create(&tmp)?;
            for l in kept {
                writeln!(out, "{l}")?;
            }
            fs::rename(tmp, path)?;
        }
        Ok(())
    }

    /// Points between `since` and `until`, from the finest tier that covers `since`.
    pub fn query(&self, since: u64, until: u64) -> Vec<Point> {
        let now = prism_core::snapshot::now();
        let age = now.saturating_sub(since);
        let tier = TIERS.iter().position(|&(_, keep)| age <= keep).unwrap_or(2);
        let Ok(f) = File::open(self.file(tier)) else { return Vec::new() };
        BufReader::new(f)
            .lines()
            .map_while(Result::ok)
            .filter_map(|l| serde_json::from_str::<Point>(&l).ok())
            .filter(|p| p.t >= since && p.t <= until)
            .collect()
    }

    pub fn size_bytes(&self) -> u64 {
        (0..TIERS.len()).filter_map(|t| fs::metadata(self.file(t)).ok()).map(|m| m.len()).sum()
    }
}

fn line_time(l: &str) -> Option<u64> {
    let rest = l.strip_prefix("{\"t\":")?;
    rest[..rest.find(',')?].parse().ok()
}

fn round(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn average(batch: &[Point]) -> Point {
    let n = batch.len().max(1) as f64;
    let mut groups: HashMap<(String, String), (f64, u64)> = HashMap::new();
    for p in batch {
        for (c, l, cores, mem) in &p.g {
            let e = groups.entry((c.clone(), l.clone())).or_default();
            e.0 += cores;
            e.1 += mem;
        }
    }
    let g = pick(groups.into_iter().map(|((c, l), (cores, mem))| (c, l, round(cores / n), (mem as f64 / n) as u64)).collect());
    let tights: Vec<f64> = batch.iter().filter_map(|p| p.tight).collect();
    let mut dk: HashMap<(String, String), (f64, u64)> = HashMap::new();
    for p in batch {
        for (name, image, cores, mem) in &p.dk {
            let e = dk.entry((name.clone(), image.clone())).or_default();
            e.0 += cores;
            e.1 += mem;
        }
    }
    let mut dk: Vec<(String, String, f64, u64)> = dk.into_iter().map(|((n, i), (c, m))| (n, i, round(c / n_f(batch)), (m as f64 / n_f(batch)) as u64)).collect();
    dk.sort_by(|a, b| b.3.cmp(&a.3));
    let dkms: Vec<u64> = batch.iter().filter_map(|p| p.dkm).collect();
    let avg_u = |f: fn(&Point) -> u64| (batch.iter().map(f).sum::<u64>() as f64 / n) as u64;
    let avg_f = |f: fn(&Point) -> f64| round(batch.iter().map(f).sum::<f64>() / n);
    Point {
        t: batch.first().map(|p| p.t).unwrap_or(0),
        cpu: avg_f(|p| p.cpu),
        mem: avg_u(|p| p.mem),
        swap: avg_u(|p| p.swap),
        cmp: avg_u(|p| p.cmp),
        tight: (!tights.is_empty()).then(|| round(tights.iter().sum::<f64>() / tights.len() as f64)),
        disk: batch.last().map(|p| p.disk).unwrap_or(0),
        rx: avg_f(|p| p.rx),
        tx: avg_f(|p| p.tx),
        ctr: batch.iter().map(|p| p.ctr).max().unwrap_or(0),
        agents: batch.iter().map(|p| p.agents).max().unwrap_or(0),
        g,
        dk,
        dkm: (!dkms.is_empty()).then(|| dkms.iter().sum::<u64>() / dkms.len() as u64),
    }
}

fn n_f(batch: &[Point]) -> f64 {
    batch.len().max(1) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolls_up_minutes() {
        let dir = std::env::temp_dir().join(format!("prism-store-{}", std::process::id()));
        let mut s = Store::open(&dir).unwrap();
        let base = 1_800_000_000 - 1_800_000_000 % 900;
        for i in 0..30 {
            let p = Point { t: base + i * 5, cpu: 2.0, mem: 100, ..Default::default() };
            s.record(p).unwrap();
        }
        let t1 = std::fs::read_to_string(s.file(1)).unwrap();
        assert_eq!(t1.lines().count(), 2, "two closed minutes");
        assert!(line_time(t1.lines().next().unwrap()).is_some());
        std::fs::remove_dir_all(dir).ok();
    }
}
