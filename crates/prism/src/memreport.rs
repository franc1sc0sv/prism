//! Memory over time, from the history the daemon already keeps (no extra sampling).
//!
//! For each group: memory held over time (GB-hours), its average and peak, and what it
//! held while swap or compressed memory grew, and while memory was under pressure.
//! "Grew" moments are the intervals where swap or compressed memory rose by at least
//! `GROWTH` bytes; the groups holding the most then are the ones macOS was making room
//! for.

use std::collections::HashMap;

use serde::Serialize;

use crate::store::Point;

/// Smallest rise in swap or compressed memory, between two points, that counts as growth.
pub const GROWTH: u64 = 64 << 20;

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct GroupMemory {
    pub category: String,
    pub label: String,
    /// Memory held over the window, in GB-hours (binary GB).
    pub gb_h: f64,
    /// Average over the whole window (absent counts as zero), and peak, in bytes.
    pub avg: u64,
    pub peak: u64,
    pub peak_t: u64,
    /// Average it held during the moments swap or compressed memory grew.
    pub held_in_growth: u64,
    /// How much it grew itself during those moments, in bytes.
    pub grew_in_growth: u64,
    /// Memory it held while memory was under pressure, in GB-hours.
    pub tight_gb_h: f64,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct MemoryReport {
    pub since: u64,
    pub until: u64,
    /// Hours of history the points cover (gaps where the daemon was off are left out).
    pub hours: f64,
    pub points: usize,
    pub avg_used: u64,
    pub peak_used: u64,
    pub peak_swap: u64,
    pub swap_start: u64,
    pub swap_end: u64,
    pub peak_compressed: u64,
    /// Hours memory was under pressure, over the hours that recorded it (older history
    /// did not, so `tight_known_hours` can be less than `hours`).
    pub tight_hours: f64,
    pub tight_known_hours: f64,
    /// Hours during which swap or compressed memory grew, and by how much in total.
    pub growth_hours: f64,
    pub swap_growth: u64,
    pub compressed_growth: u64,
    /// Largest GB-hours first.
    pub groups: Vec<GroupMemory>,
}

const GB: f64 = (1u64 << 30) as f64;

/// Builds the report from history points (any tier), oldest first or not.
pub fn report(points: &[Point], since: u64, until: u64) -> MemoryReport {
    let mut pts: Vec<&Point> = points.iter().filter(|p| p.t >= since && p.t <= until).collect();
    pts.sort_by_key(|p| p.t);
    let mut r = MemoryReport { since, until, points: pts.len(), ..Default::default() };
    if pts.is_empty() {
        return r;
    }
    // Each point stands for the time until the next one, capped so a gap (the daemon was
    // off, the Mac slept) does not count as hours of holding memory.
    let mut gaps: Vec<u64> = pts.windows(2).map(|w| w[1].t - w[0].t).filter(|&d| d > 0).collect();
    gaps.sort_unstable();
    let step = gaps.get(gaps.len() / 2).copied().unwrap_or(60).max(1);
    let cap = step * 3;
    let dts: Vec<f64> = (0..pts.len())
        .map(|i| match pts.get(i + 1) {
            Some(n) => (n.t - pts[i].t).min(cap) as f64,
            None => step as f64,
        })
        .collect();

    #[derive(Default)]
    struct Acc {
        byte_s: f64,
        peak: u64,
        peak_t: u64,
        growth_byte_s: f64,
        grew: u64,
        tight_byte_s: f64,
    }
    let mut acc: HashMap<(String, String), Acc> = HashMap::new();
    let mut used_s = 0.0;
    let mut total_s = 0.0;
    let mut growth_s = 0.0;
    let mut prev_mem: HashMap<(String, String), u64> = HashMap::new();
    r.swap_start = pts[0].swap;
    r.swap_end = pts[pts.len() - 1].swap;
    for (i, p) in pts.iter().enumerate() {
        let dt = dts[i];
        total_s += dt;
        used_s += p.mem as f64 * dt;
        r.peak_used = r.peak_used.max(p.mem);
        r.peak_swap = r.peak_swap.max(p.swap);
        r.peak_compressed = r.peak_compressed.max(p.cmp);
        if let Some(t) = p.tight {
            r.tight_known_hours += dt / 3600.0;
            r.tight_hours += t * dt / 3600.0;
        }
        // Growth is judged over the interval that ends at this point.
        let growing = i > 0 && {
            let q = pts[i - 1];
            let ds = p.swap.saturating_sub(q.swap);
            let dc = if p.cmp > 0 && q.cmp > 0 { p.cmp.saturating_sub(q.cmp) } else { 0 };
            if ds >= GROWTH || dc >= GROWTH {
                r.swap_growth += ds;
                r.compressed_growth += dc;
                true
            } else {
                false
            }
        };
        let interval = if i > 0 { (p.t - pts[i - 1].t).min(cap) as f64 } else { 0.0 };
        if growing {
            growth_s += interval;
        }
        let mut now_mem: HashMap<(String, String), u64> = HashMap::new();
        for (c, l, _, m) in &p.g {
            let key = (c.clone(), l.clone());
            let a = acc.entry(key.clone()).or_default();
            a.byte_s += *m as f64 * dt;
            if *m > a.peak {
                a.peak = *m;
                a.peak_t = p.t;
            }
            if let Some(t) = p.tight {
                a.tight_byte_s += *m as f64 * t * dt;
            }
            if growing {
                a.growth_byte_s += *m as f64 * interval;
                a.grew += m.saturating_sub(prev_mem.get(&key).copied().unwrap_or(*m));
            }
            now_mem.insert(key, *m);
        }
        prev_mem = now_mem;
    }
    r.hours = round(total_s / 3600.0);
    r.tight_hours = round(r.tight_hours);
    r.tight_known_hours = round(r.tight_known_hours);
    r.growth_hours = round(growth_s / 3600.0);
    r.avg_used = (used_s / total_s.max(1.0)) as u64;
    let mut groups: Vec<GroupMemory> = acc
        .into_iter()
        .map(|((category, label), a)| GroupMemory {
            category,
            label,
            gb_h: round(a.byte_s / GB / 3600.0),
            avg: (a.byte_s / total_s.max(1.0)) as u64,
            peak: a.peak,
            peak_t: a.peak_t,
            held_in_growth: if growth_s > 0.0 { (a.growth_byte_s / growth_s) as u64 } else { 0 },
            grew_in_growth: a.grew,
            tight_gb_h: round(a.tight_byte_s / GB / 3600.0),
        })
        .collect();
    groups.sort_by(|a, b| b.gb_h.total_cmp(&a.gb_h).then(b.peak.cmp(&a.peak)));
    r.groups = groups;
    r
}

fn round(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: u64 = 1 << 30;

    fn point(t: u64, swap: u64, tight: f64, groups: &[(&str, u64)]) -> Point {
        Point {
            t,
            mem: groups.iter().map(|g| g.1).sum(),
            swap,
            cmp: 2 * G,
            tight: Some(tight),
            g: groups.iter().map(|(l, m)| ("app".to_string(), l.to_string(), 0.0, *m)).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn ranks_groups_by_memory_held_over_time_not_by_a_moment() {
        // An hour of minutes: "Big" holds 4 GB all along; "Spike" holds 8 GB for 5 minutes.
        let pts: Vec<Point> = (0..60)
            .map(|i| {
                let spike = if (30..35).contains(&i) { 8 * G } else { 0 };
                point(i * 60, G, 0.0, &[("Big", 4 * G), ("Spike", spike)])
            })
            .collect();
        let r = report(&pts, 0, u64::MAX);
        assert_eq!(r.points, 60);
        assert!((r.hours - 1.0).abs() < 0.02, "{}", r.hours);
        assert_eq!(r.groups[0].label, "Big");
        assert!((r.groups[0].gb_h - 4.0).abs() < 0.1, "{}", r.groups[0].gb_h);
        let spike = &r.groups[1];
        assert_eq!(spike.peak, 8 * G);
        assert_eq!(spike.peak_t, 30 * 60);
        assert!((spike.gb_h - 8.0 * 5.0 / 60.0).abs() < 0.05, "{}", spike.gb_h);
    }

    #[test]
    fn names_who_grew_while_swap_grew() {
        let mut pts = Vec::new();
        for i in 0..10u64 {
            // Swap grows from minute 5 to 7 while "Tests" climbs; "Idle" stays flat.
            let swapping = (5..8).contains(&i);
            let swap = G + i.saturating_sub(4).min(3) * (512 << 20);
            let tests = if i >= 5 { (i - 4).min(3) * 2 * G } else { 0 };
            pts.push(point(i * 60, swap, if swapping { 1.0 } else { 0.0 }, &[("Idle", 3 * G), ("Tests", tests)]));
        }
        let r = report(&pts, 0, u64::MAX);
        assert!((r.growth_hours - 3.0 / 60.0).abs() < 0.01, "{}", r.growth_hours);
        assert_eq!(r.swap_growth, 3 * (512 << 20));
        let tests = r.groups.iter().find(|g| g.label == "Tests").unwrap();
        let idle = r.groups.iter().find(|g| g.label == "Idle").unwrap();
        assert_eq!(tests.grew_in_growth, 6 * G, "it grew by 2 GB in each of the three intervals");
        assert_eq!(idle.grew_in_growth, 0);
        assert_eq!(tests.held_in_growth, 4 * G, "2, 4 and 6 GB: 4 GB on average");
        assert!((r.tight_hours - 3.0 / 60.0).abs() < 0.01);
        assert!(tests.tight_gb_h > idle.tight_gb_h * 1.2, "{} vs {}", tests.tight_gb_h, idle.tight_gb_h);
    }

    #[test]
    fn a_gap_in_history_is_not_counted_as_holding_memory() {
        let mut pts: Vec<Point> = (0..30).map(|i| point(i * 60, G, 0.0, &[("A", G)])).collect();
        // The daemon was off for ten hours.
        pts.extend((0..30).map(|i| point(36_000 + i * 60, G, 0.0, &[("A", G)])));
        let r = report(&pts, 0, u64::MAX);
        assert!(r.hours < 1.1, "{}", r.hours);
        assert!(r.groups[0].gb_h < 1.1);
    }

    #[test]
    fn old_lines_without_pressure_are_left_out_of_pressure_hours() {
        let mut pts: Vec<Point> = (0..30).map(|i| Point { tight: None, ..point(i * 60, G, 0.0, &[("A", G)]) }).collect();
        pts.extend((30..60).map(|i| point(i * 60, G, 1.0, &[("A", G)])));
        let r = report(&pts, 0, u64::MAX);
        assert!((r.tight_known_hours - 0.5).abs() < 0.02, "{}", r.tight_known_hours);
        assert!((r.tight_hours - 0.5).abs() < 0.02);
    }
}

/// The snapshot, the history and the session recordings must agree on when memory was
/// under pressure: all three come from the same sample's `memory.pressure`.
#[cfg(test)]
mod agreement {
    use prism_core::classify::{Category, Proc};
    use prism_core::sampler::ProcInfo;
    use prism_core::sessions::{MachineTick, Recorder};
    use prism_core::snapshot::Snapshot;

    use crate::store::Point;

    #[test]
    fn history_and_sessions_count_the_same_time_under_pressure() {
        let app = Proc {
            info: ProcInfo { pid: 50, ppid: 1, uid: 501, name: "Slack".into(), path: "/Applications/Slack.app/x".into(), start: 1, cpu_ns: 0, mem: 1 << 30, resident: 1 << 30, cores: 0.1, readable: true },
            category: Category::App,
            label: "Slack".into(),
            app: Some("Slack".into()),
            agent: None,
            project: None,
            orphan: false,
        };
        let pattern = [0u8, 0, 1, 1, 1, 2, 0, 1, 0, 0, 1, 1];
        let mut rec = Recorder::new();
        let mut points = Vec::new();
        for (i, &level) in pattern.iter().enumerate() {
            let t = 1000 + i as u64 * 5;
            let mut snap = Snapshot { ts: t, ..Default::default() };
            snap.memory.pressure = level;
            points.push(Point::from_snapshot(&snap));
            let tick = MachineTick { t, dt: 5.0, cores: 10, busy: 1.0, pressure: snap.memory.pressure, used: 8 << 30 };
            rec.observe(tick, std::slice::from_ref(&app), &mut |p| (p.info.name.clone(), String::new()));
        }
        let s = rec.live().next().unwrap();
        let r = super::report(&points, 0, u64::MAX);
        let tight_points = pattern.iter().filter(|&&l| l >= 1).count() as f64;
        assert_eq!(s.tight_s, tight_points * 5.0);
        assert!((r.tight_hours * 3600.0 - s.tight_s).abs() < 18.0, "history {} h, session {} s", r.tight_hours, s.tight_s);
    }
}
