//! Tiered history in plain JSON-lines files (readable by people and by Claude).
//!
//! tier 0: one line per sample (every 5 s), kept 1 hour
//! tier 1: one line per minute (averages), kept 7 days
//! tier 2: one line per 15 minutes (averages), kept 90 days
//!
//! Each line holds machine totals plus the top groups. Roughly 1 KB per line, so
//! the three tiers stay around 20 MB. Files are trimmed in place once an hour.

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
    pub disk: u64,
    pub rx: f64,
    pub tx: f64,
    /// Running containers and agent sessions.
    pub ctr: u32,
    pub agents: u32,
    /// Top groups: [category, label, cores, mem]
    pub g: Vec<(String, String, f64, u64)>,
}

impl Point {
    pub fn from_snapshot(s: &Snapshot) -> Self {
        let g = s
            .groups
            .iter()
            .filter(|g| g.cores >= 0.02 || g.mem >= 256 << 20)
            .take(16)
            .map(|g| (serde_json::to_value(g.category).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(), g.label.clone(), round(g.cores), g.mem))
            .collect();
        Point {
            t: s.ts,
            cpu: round(s.cpu.busy),
            mem: s.memory.used,
            swap: s.memory.swap_used,
            disk: s.disk.used,
            rx: s.net.rx_rate.round(),
            tx: s.net.tx_rate.round(),
            ctr: s.docker.containers.iter().filter(|c| c.state == "running").count() as u32,
            agents: s.agents.len() as u32,
            g,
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
    let mut g: Vec<(String, String, f64, u64)> =
        groups.into_iter().map(|((c, l), (cores, mem))| (c, l, round(cores / n), (mem as f64 / n) as u64)).collect();
    g.sort_by(|a, b| b.2.total_cmp(&a.2));
    g.truncate(16);
    let avg_u = |f: fn(&Point) -> u64| (batch.iter().map(f).sum::<u64>() as f64 / n) as u64;
    let avg_f = |f: fn(&Point) -> f64| round(batch.iter().map(f).sum::<f64>() / n);
    Point {
        t: batch.first().map(|p| p.t).unwrap_or(0),
        cpu: avg_f(|p| p.cpu),
        mem: avg_u(|p| p.mem),
        swap: avg_u(|p| p.swap),
        disk: batch.last().map(|p| p.disk).unwrap_or(0),
        rx: avg_f(|p| p.rx),
        tx: avg_f(|p| p.tx),
        ctr: batch.iter().map(|p| p.ctr).max().unwrap_or(0),
        agents: batch.iter().map(|p| p.agents).max().unwrap_or(0),
        g,
    }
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
