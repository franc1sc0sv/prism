//! Finished sessions, kept as JSON lines in `sessions.jsonl` (one session per line,
//! with its timeline), plus an in-memory index of summaries and of what each kind of
//! work usually costs.
//!
//! Kept 30 days and at most ~25 MB; the oldest lines go first.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use prism_core::sessions::{Kind, Open, Session, Usual, assess};

const KEEP_SECS: u64 = 30 * 86400;
const MAX_BYTES: u64 = 25 << 20;
/// Runs remembered per kind of work for the "usual" comparison.
const RUNS: usize = 20;

pub struct Recordings {
    dir: PathBuf,
    index: Vec<Session>,
    runs: HashMap<String, VecDeque<(String, f64, u64, f64)>>,
    last_trim: u64,
}

impl Recordings {
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(dir)?;
        let mut r = Recordings { dir: dir.to_path_buf(), index: Vec::new(), runs: HashMap::new(), last_trim: 0 };
        if let Ok(f) = File::open(r.file()) {
            for line in BufReader::new(f).lines().map_while(Result::ok) {
                if let Ok(s) = serde_json::from_str::<Session>(&line) {
                    r.remember(&s);
                    r.index.push(s.summary());
                }
            }
        }
        Ok(r)
    }

    fn file(&self) -> PathBuf {
        self.dir.join("sessions.jsonl")
    }

    fn open_file(&self) -> PathBuf {
        self.dir.join("sessions-open.json")
    }

    fn remember(&mut self, s: &Session) {
        let runs = self.runs.entry(s.signature()).or_default();
        runs.push_back((s.id.clone(), s.cpu_s, s.peak_mem, s.duration()));
        while runs.len() > RUNS {
            runs.pop_front();
        }
    }

    /// What this kind of work usually costs, from other finished runs (never itself).
    pub fn usual(&self, s: &Session) -> Option<Usual> {
        let runs: Vec<(f64, u64, f64)> =
            self.runs.get(&s.signature())?.iter().filter(|r| r.0 != s.id).map(|r| (r.1, r.2, r.3)).collect();
        Usual::of(&runs)
    }

    /// Judge a finished session against its usual runs, then keep it.
    pub fn add(&mut self, mut s: Session) -> std::io::Result<()> {
        s.flags = assess(&s, self.usual(&s).as_ref());
        let mut line = serde_json::to_vec(&s).map_err(std::io::Error::other)?;
        line.push(b'\n');
        OpenOptions::new().create(true).append(true).open(self.file())?.write_all(&line)?;
        self.remember(&s);
        self.index.push(s.summary());
        let now = prism_core::snapshot::now();
        let big = fs::metadata(self.file()).map(|m| m.len() > MAX_BYTES).unwrap_or(false);
        if big || now >= self.last_trim + 3600 {
            self.trim(now)?;
            self.last_trim = now;
        }
        Ok(())
    }

    /// Drop sessions older than 30 days, then the oldest until the file fits.
    fn trim(&mut self, now: u64) -> std::io::Result<()> {
        let Ok(f) = File::open(self.file()) else { return Ok(()) };
        let cutoff = now.saturating_sub(KEEP_SECS);
        let mut lines: Vec<(u64, String)> = BufReader::new(f)
            .lines()
            .map_while(Result::ok)
            .filter_map(|l| {
                let end = serde_json::from_str::<Session>(&l).ok()?.end?;
                (end >= cutoff).then_some((end, l))
            })
            .collect();
        let mut size: u64 = lines.iter().map(|(_, l)| l.len() as u64 + 1).sum();
        let target = MAX_BYTES * 4 / 5;
        let mut drop = 0;
        while size > target && drop < lines.len() {
            size -= lines[drop].1.len() as u64 + 1;
            drop += 1;
        }
        lines.drain(..drop);
        let tmp = self.file().with_extension("tmp");
        let mut out = File::create(&tmp)?;
        for (_, l) in &lines {
            writeln!(out, "{l}")?;
        }
        fs::rename(tmp, self.file())?;
        let keep: std::collections::HashSet<String> =
            lines.iter().filter_map(|(_, l)| serde_json::from_str::<Session>(l).ok().map(|s| s.id)).collect();
        self.index.retain(|s| keep.contains(&s.id));
        Ok(())
    }

    /// Finished sessions that overlap [since, until], newest first.
    pub fn list(&self, since: u64, until: u64, kind: Option<Kind>) -> Vec<Session> {
        let mut v: Vec<Session> = self
            .index
            .iter()
            .filter(|s| s.end.unwrap_or(s.last) >= since && s.start <= until)
            .filter(|s| kind.is_none_or(|k| s.kind == k))
            .cloned()
            .collect();
        v.sort_by(|a, b| b.end.cmp(&a.end));
        v
    }

    /// One finished session with its timeline.
    pub fn get(&self, id: &str) -> Option<Session> {
        let needle = format!("\"id\":{}", serde_json::to_string(id).ok()?);
        let f = File::open(self.file()).ok()?;
        BufReader::new(f)
            .lines()
            .map_while(Result::ok)
            .filter(|l| l.contains(&needle))
            .filter_map(|l| serde_json::from_str::<Session>(&l).ok())
            .find(|s| s.id == id)
    }

    /// Finished commands an agent session ran.
    pub fn children(&self, parent: &str) -> Vec<Session> {
        self.index.iter().filter(|s| s.parent.as_deref() == Some(parent)).cloned().collect()
    }

    pub fn save_open(&self, open: &[Open]) {
        let path = self.open_file();
        let tmp = path.with_extension("tmp");
        if let Ok(text) = serde_json::to_string(open)
            && fs::write(&tmp, text).is_ok()
        {
            let _ = fs::rename(tmp, path);
        }
    }

    /// Sessions that were open when the daemon last stopped.
    pub fn load_open(&self) -> Vec<Open> {
        fs::read_to_string(self.open_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn size_bytes(&self) -> u64 {
        fs::metadata(self.file()).map(|m| m.len()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, label: &str, cpu_s: f64, end: u64) -> Session {
        Session {
            id: id.into(),
            kind: Kind::Command,
            label: label.into(),
            start: end - 30,
            end: Some(end),
            last: end,
            observed: 30.0,
            cpu_s,
            peak_mem: 100 << 20,
            series: vec![prism_core::sessions::Sample { t: end - 30, c: 1.0, m: 1, b: 1.0 }],
            ..Default::default()
        }
    }

    #[test]
    fn keeps_judges_and_reloads_sessions() {
        let dir = std::env::temp_dir().join(format!("prism-rec-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let now = prism_core::snapshot::now();
        let mut r = Recordings::open(&dir).unwrap();
        for i in 0..3 {
            r.add(run(&format!("c{i}"), "pnpm test", 4.0, now - 300 + i * 40)).unwrap();
        }
        r.add(run("c3", "pnpm test", 20.0, now - 10)).unwrap();
        r.add(run("other", "cargo build", 20.0, now - 5)).unwrap();

        let list = r.list(now - 3600, now, None);
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].id, "other", "newest first");
        assert!(list[0].series.is_empty(), "lists carry no timelines");
        let c3 = list.iter().find(|s| s.id == "c3").unwrap();
        assert!(c3.flags.iter().any(|f| f.id == "heavier"), "{:?}", c3.flags);
        assert!(list.iter().find(|s| s.id == "other").unwrap().flags.is_empty(), "no usual runs to compare with");

        let full = r.get("c3").unwrap();
        assert_eq!(full.series.len(), 1, "a single session has its timeline");
        assert!(r.get("c").is_none(), "ids match exactly");

        // A restart reads everything back, including what is usual.
        let r2 = Recordings::open(&dir).unwrap();
        assert_eq!(r2.list(0, now, Some(Kind::Command)).len(), 5);
        assert_eq!(r2.usual(&run("x", "pnpm test", 1.0, now)).unwrap().runs, 4);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn old_sessions_are_dropped() {
        let dir = std::env::temp_dir().join(format!("prism-rec-old-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let now = prism_core::snapshot::now();
        let mut r = Recordings::open(&dir).unwrap();
        r.add(run("old", "x", 5.0, now - 40 * 86400)).unwrap();
        r.add(run("new", "x", 5.0, now)).unwrap();
        r.trim(now).unwrap();
        let ids: Vec<String> = Recordings::open(&dir).unwrap().list(0, now, None).into_iter().map(|s| s.id).collect();
        assert_eq!(ids, vec!["new"]);
        fs::remove_dir_all(dir).ok();
    }
}
