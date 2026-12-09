//! Where the Mac's resources went over a window, from data the daemon already keeps:
//! the history (groups and containers, every minute) and the session recordings
//! (agents, commands and apps, start to end). No extra sampling.
//!
//! - **Groups:** CPU over time (core-hours), memory over time (GB-hours), peaks, what each
//!   held while swap or compressed memory grew, and the CPU each used while the Mac was
//!   saturated.
//! - **Containers:** the same for each container, plus how much more Docker's VM held
//!   than its containers used.
//! - **Costs:** every kind of work (a command in a project, an agent, an app) with its
//!   runs, core-hours, memory and how often it saturated the Mac or squeezed memory.
//! - **Hints:** the few things worth fixing, in plain words.

use std::collections::HashMap;

use prism_core::sessions::{Kind, SATURATED, Session};
use serde::Serialize;

use crate::store::Point;

/// Smallest rise in swap or compressed memory, between two points, that counts as growth.
pub const GROWTH: u64 = 64 << 20;

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct GroupUsage {
    pub category: String,
    pub label: String,
    /// CPU over the window in core-hours, its average over the window and its peak.
    pub core_h: f64,
    pub avg_cores: f64,
    pub peak_cores: f64,
    /// Core-hours it used while the Mac's CPU was saturated.
    pub sat_core_h: f64,
    /// Memory held over the window, in GB-hours (binary GB).
    pub gb_h: f64,
    /// Average over the whole window (absent counts as zero), and peak, in bytes.
    pub avg: u64,
    pub peak: u64,
    pub peak_t: u64,
    /// Average it held during the moments swap or compressed memory grew.
    pub held_in_growth: u64,
    /// The sum of its own rises during those moments, in bytes.
    pub grew_in_growth: u64,
    /// Memory it held while memory was under pressure, in GB-hours.
    pub tight_gb_h: f64,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct ContainerUsage {
    pub name: String,
    pub image: String,
    pub gb_h: f64,
    /// Average while it ran, and peak, in bytes.
    pub avg: u64,
    pub peak: u64,
    pub core_h: f64,
    pub first: u64,
    pub last: u64,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct DockerUsage {
    /// Docker's VM and its containers over the minutes both were known, in GB-hours.
    pub vm_gb_h: f64,
    pub containers_gb_h: f64,
    /// What the VM held beyond its containers (mostly Linux's file cache): average and peak.
    pub extra_avg: u64,
    pub extra_peak: u64,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Usage {
    pub since: u64,
    pub until: u64,
    /// Hours of history the points cover (gaps where the daemon was off are left out).
    pub hours: f64,
    pub points: usize,
    pub cores: u32,
    pub avg_cpu: f64,
    pub peak_cpu: f64,
    /// Hours the Mac's CPU was saturated (at least 90% of its cores busy).
    pub saturated_hours: f64,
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
    pub groups: Vec<GroupUsage>,
    pub containers: Vec<ContainerUsage>,
    pub docker: Option<DockerUsage>,
}

const GB: f64 = (1u64 << 30) as f64;

/// Builds the usage part from history points (any tier, any order).
pub fn usage(points: &[Point], since: u64, until: u64, cores: u32) -> Usage {
    let mut pts: Vec<&Point> = points.iter().filter(|p| p.t >= since && p.t <= until).collect();
    pts.sort_by_key(|p| p.t);
    let mut r = Usage { since, until, cores, points: pts.len(), ..Default::default() };
    if pts.is_empty() {
        return r;
    }
    // Each point stands for the time until the next one, capped so a gap (the daemon was
    // off, the Mac slept) does not count as hours of use.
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
        core_s: f64,
        peak_cores: f64,
        sat_core_s: f64,
        byte_s: f64,
        peak: u64,
        peak_t: u64,
        growth_byte_s: f64,
        grew: u64,
        tight_byte_s: f64,
    }
    #[derive(Default)]
    struct Ctr {
        byte_s: f64,
        secs: f64,
        peak: u64,
        core_s: f64,
        first: u64,
        last: u64,
    }
    let mut acc: HashMap<(String, String), Acc> = HashMap::new();
    let mut ctrs: HashMap<(String, String), Ctr> = HashMap::new();
    let mut dock = DockerUsage::default();
    let (mut vm_s, mut ctr_s, mut extra_s, mut dock_secs) = (0.0, 0.0, 0.0, 0.0);
    // Lines written before the sampler's CPU fix can hold impossible spikes; no group can
    // use more cores than the Mac has.
    let max_cores = if cores > 0 { cores as f64 } else { f64::MAX };
    let (mut used_s, mut cpu_s, mut total_s, mut growth_s, mut sat_s) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let mut prev_mem: HashMap<(String, String), u64> = HashMap::new();
    r.swap_start = pts[0].swap;
    r.swap_end = pts[pts.len() - 1].swap;
    for (i, p) in pts.iter().enumerate() {
        let dt = dts[i];
        total_s += dt;
        used_s += p.mem as f64 * dt;
        cpu_s += p.cpu * dt;
        r.peak_cpu = r.peak_cpu.max(p.cpu.min(max_cores));
        r.peak_used = r.peak_used.max(p.mem);
        r.peak_swap = r.peak_swap.max(p.swap);
        r.peak_compressed = r.peak_compressed.max(p.cmp);
        let saturated = cores > 0 && p.cpu >= cores as f64 * SATURATED;
        if saturated {
            sat_s += dt;
        }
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
        let mut vm_mem = 0;
        for (c, l, cores, m) in &p.g {
            let key = (c.clone(), l.clone());
            if c == "vm" {
                vm_mem += m;
            }
            let a = acc.entry(key.clone()).or_default();
            a.core_s += cores * dt;
            a.peak_cores = a.peak_cores.max(cores.min(max_cores));
            if saturated {
                a.sat_core_s += cores * dt;
            }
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
        for (name, image, cores, m) in &p.dk {
            let c = ctrs.entry((name.clone(), image.clone())).or_insert_with(|| Ctr { first: p.t, ..Default::default() });
            c.byte_s += *m as f64 * dt;
            c.secs += dt;
            c.peak = c.peak.max(*m);
            c.core_s += cores * dt;
            c.last = p.t;
        }
        if let Some(inside) = p.dkm
            && vm_mem > 0
        {
            dock_secs += dt;
            vm_s += vm_mem as f64 * dt;
            ctr_s += inside as f64 * dt;
            let extra = vm_mem.saturating_sub(inside);
            extra_s += extra as f64 * dt;
            dock.extra_peak = dock.extra_peak.max(extra);
        }
    }
    let total = total_s.max(1.0);
    r.hours = round(total_s / 3600.0);
    r.avg_cpu = round(cpu_s / total);
    r.saturated_hours = round(sat_s / 3600.0);
    r.tight_hours = round(r.tight_hours);
    r.tight_known_hours = round(r.tight_known_hours);
    r.growth_hours = round(growth_s / 3600.0);
    r.avg_used = (used_s / total) as u64;
    let mut groups: Vec<GroupUsage> = acc
        .into_iter()
        .map(|((category, label), a)| GroupUsage {
            category,
            label,
            core_h: round(a.core_s / 3600.0),
            avg_cores: round(a.core_s / total),
            peak_cores: a.peak_cores,
            sat_core_h: round(a.sat_core_s / 3600.0),
            gb_h: round(a.byte_s / GB / 3600.0),
            avg: (a.byte_s / total) as u64,
            peak: a.peak,
            peak_t: a.peak_t,
            held_in_growth: if growth_s > 0.0 { (a.growth_byte_s / growth_s) as u64 } else { 0 },
            grew_in_growth: a.grew,
            tight_gb_h: round(a.tight_byte_s / GB / 3600.0),
        })
        .collect();
    groups.sort_by(|a, b| b.gb_h.total_cmp(&a.gb_h).then(b.peak.cmp(&a.peak)));
    r.groups = groups;
    let mut containers: Vec<ContainerUsage> = ctrs
        .into_iter()
        .map(|((name, image), c)| ContainerUsage {
            name,
            image,
            gb_h: round(c.byte_s / GB / 3600.0),
            avg: (c.byte_s / c.secs.max(1.0)) as u64,
            peak: c.peak,
            core_h: round(c.core_s / 3600.0),
            first: c.first,
            last: c.last,
        })
        .collect();
    containers.sort_by(|a, b| b.gb_h.total_cmp(&a.gb_h).then(b.peak.cmp(&a.peak)));
    r.containers = containers;
    if dock_secs > 0.0 {
        dock.vm_gb_h = round(vm_s / GB / 3600.0);
        dock.containers_gb_h = round(ctr_s / GB / 3600.0);
        dock.extra_avg = (extra_s / dock_secs) as u64;
        r.docker = Some(dock);
    }
    r
}

/// One kind of work (a command in a project, an agent, an app) over the window.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Cost {
    pub kind: Kind,
    pub label: String,
    pub project: Option<String>,
    pub runs: u32,
    pub running: u32,
    /// Its total CPU in core-hours and the hours it ran (summed over runs).
    pub core_h: f64,
    pub hours: f64,
    /// Memory held over its runs in GB-hours, the largest peak and the usual peak.
    pub gb_h: f64,
    pub peak_mem: u64,
    pub avg_peak_mem: u64,
    /// Runs flagged for saturating the Mac's CPU, for squeezing memory, for being slowed
    /// by others, and for memory that kept growing.
    pub saturated_runs: u32,
    pub squeeze_runs: u32,
    pub slowed_runs: u32,
    pub leak_runs: u32,
    pub last: u64,
}

/// Sums sessions by kind of work. A session counts whole, even when it started before
/// the window. Agent sessions include the commands they ran.
pub fn costs(sessions: &[Session]) -> Vec<Cost> {
    let mut map: HashMap<(Kind, String, Option<String>), Cost> = HashMap::new();
    for s in sessions {
        let c = map.entry((s.kind, s.label.clone(), s.project.clone())).or_insert_with(|| Cost {
            kind: s.kind,
            label: s.label.clone(),
            project: s.project.clone(),
            ..Default::default()
        });
        c.runs += 1;
        c.running += s.running() as u32;
        c.core_h += s.cpu_s / 3600.0;
        c.hours += s.observed / 3600.0;
        c.gb_h += s.avg_mem as f64 * s.observed / GB / 3600.0;
        c.peak_mem = c.peak_mem.max(s.peak_mem);
        c.avg_peak_mem += s.peak_mem; // divided below
        let has = |id: &str| s.flags.iter().any(|f| f.id == id) as u32;
        c.saturated_runs += has("cause");
        c.squeeze_runs += has("squeeze");
        c.slowed_runs += has("slowed").max(has("memory"));
        c.leak_runs += has("leak");
        c.last = c.last.max(s.end.unwrap_or(s.last));
    }
    let mut v: Vec<Cost> = map
        .into_values()
        .map(|mut c| {
            c.avg_peak_mem /= c.runs.max(1) as u64;
            c.core_h = round(c.core_h);
            c.hours = round(c.hours);
            c.gb_h = round(c.gb_h);
            c
        })
        .collect();
    v.sort_by(|a, b| b.core_h.total_cmp(&a.core_h).then(b.gb_h.total_cmp(&a.gb_h)));
    v
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hint {
    /// "high" | "medium" | "low"
    pub level: String,
    pub text: String,
    /// An action the app can preview (see actions.rs), when one fixes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
}

/// The things worth fixing, most important first.
pub fn hints(u: &Usage, costs: &[Cost]) -> Vec<Hint> {
    let mut out = Vec::new();
    let hint = |level: &str, text: String, action: Option<&str>| Hint { level: level.into(), text, action: action.map(String::from) };
    let gb = |b: u64| crate::render::gb(b);
    let name = |g: &GroupUsage| g.label.clone();
    let not_macos = |g: &&GroupUsage| g.category != "system";

    if u.growth_hours >= 0.05 {
        let mut by: Vec<&GroupUsage> = u.groups.iter().filter(not_macos).filter(|g| g.held_in_growth >= 256 << 20).collect();
        by.sort_by(|a, b| b.held_in_growth.cmp(&a.held_in_growth));
        let who: Vec<String> = by.iter().take(3).map(|g| format!("{} ({})", name(g), gb(g.held_in_growth))).collect();
        if !who.is_empty() {
            out.push(hint(
                if u.peak_swap >= 4 << 30 { "high" } else { "medium" },
                format!(
                    "Swap grew during {:.1} h and peaked at {}. Holding the most memory then: {}.",
                    u.growth_hours,
                    gb(u.peak_swap),
                    who.join(", ")
                ),
                None,
            ));
        }
    }
    if let Some(d) = &u.docker
        && d.extra_avg >= 3 << 29
    {
        out.push(hint(
            if d.extra_avg >= 4 << 30 { "high" } else { "medium" },
            format!(
                "Docker's VM held {} more than its containers used on average ({} at most). It is Linux's file cache, and it grows back after every heavy run. Lasting fix: lower Docker's memory limit (Docker Desktop › Settings › Resources) so the cache cannot grow past it. \"Give it back\" only frees it until the next run.",
                gb(d.extra_avg),
                gb(d.extra_peak)
            ),
            Some("docker-release"),
        ));
    }
    if u.saturated_hours >= 0.1 {
        let mut by: Vec<&GroupUsage> = u.groups.iter().filter(|g| g.sat_core_h > 0.0).collect();
        by.sort_by(|a, b| b.sat_core_h.total_cmp(&a.sat_core_h));
        let who: Vec<String> = by.iter().take(3).map(|g| format!("{} ({:.1} core-h)", name(g), g.sat_core_h)).collect();
        out.push(hint(
            if u.saturated_hours >= 1.0 { "high" } else { "medium" },
            format!("The CPU was saturated for {:.1} h. Using it most then: {}.", u.saturated_hours, who.join(", ")),
            None,
        ));
    }
    let what = |c: &Cost| match &c.project {
        Some(p) => format!("“{}” in {p}", c.label),
        None => format!("“{}”", c.label),
    };
    let commands: Vec<&Cost> = costs.iter().filter(|c| c.kind == Kind::Command).collect();
    // The heaviest work, even when nothing flagged it: that is where tuning pays most.
    let mut big: Vec<&&Cost> = commands.iter().filter(|c| c.peak_mem >= 4 << 30).collect();
    big.sort_by(|a, b| b.peak_mem.cmp(&a.peak_mem));
    if !big.is_empty() {
        let who: Vec<String> = big.iter().take(3).map(|c| format!("{} ({})", what(c), gb(c.peak_mem))).collect();
        out.push(hint(
            if big[0].peak_mem >= 8 << 30 { "high" } else { "medium" },
            format!("Commands with the biggest memory peaks: {}. Fewer workers, or a memory cap per worker, keeps them out of swap.", who.join(", ")),
            None,
        ));
    }
    let mut heavy: Vec<&&Cost> = commands.iter().filter(|c| c.core_h >= 1.0).collect();
    heavy.sort_by(|a, b| b.core_h.total_cmp(&a.core_h));
    if !heavy.is_empty() {
        let who: Vec<String> = heavy.iter().take(3).map(|c| format!("{} ({:.1} core-h in {} run{})", what(c), c.core_h, c.runs, if c.runs == 1 { "" } else { "s" })).collect();
        out.push(hint("medium", format!("Commands that used the most CPU: {}.", who.join(", ")), None));
    }
    for c in commands {
        let what = what(c);
        // Tiny runs that saturated the Mac for a moment are not worth a line.
        if c.saturated_runs >= 2 && c.core_h >= 0.5 {
            out.push(hint(
                "medium",
                format!("{what} saturated the CPU in {} of {} runs ({:.1} core-h). Limit its workers or threads.", c.saturated_runs, c.runs, c.core_h),
                None,
            ));
        }
        if c.squeeze_runs >= 1 {
            out.push(hint(
                "medium",
                format!("{what} squeezed memory in {} of {} runs (peak {}): it was a main reason macOS swapped.", c.squeeze_runs, c.runs, gb(c.peak_mem)),
                None,
            ));
        }
        if c.leak_runs >= 1 {
            out.push(hint("low", format!("{what} kept growing in {} run(s), up to {}. A restart gives it back.", c.leak_runs, gb(c.peak_mem)), None));
        }
    }
    // Groups whose peak is far above their usual: worth knowing what spikes them.
    for g in u.groups.iter().filter(not_macos).take(8) {
        if g.peak >= 4 << 30 && g.peak as f64 >= g.avg as f64 * 2.5 {
            out.push(hint("low", format!("{} peaked at {} (average {}).", name(g), gb(g.peak), gb(g.avg)), None));
        }
    }
    let rank = |h: &Hint| match h.level.as_str() {
        "high" => 0,
        "medium" => 1,
        _ => 2,
    };
    out.sort_by_key(rank);
    out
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

    fn report(points: &[Point]) -> Usage {
        usage(points, 0, u64::MAX, 10)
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
        let r = report(&pts);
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
        let r = report(&pts);
        assert!((r.growth_hours - 3.0 / 60.0).abs() < 0.01, "{}", r.growth_hours);
        assert_eq!(r.swap_growth, 3 * (512 << 20));
        let tests = r.groups.iter().find(|g| g.label == "Tests").unwrap();
        let idle = r.groups.iter().find(|g| g.label == "Idle").unwrap();
        assert_eq!(tests.grew_in_growth, 6 * G, "it grew by 2 GB in each of the three intervals");
        assert_eq!(idle.grew_in_growth, 0);
        assert_eq!(tests.held_in_growth, 4 * G, "2, 4 and 6 GB: 4 GB on average");
        assert!((r.tight_hours - 3.0 / 60.0).abs() < 0.01);
        assert!(tests.tight_gb_h > idle.tight_gb_h * 1.2, "{} vs {}", tests.tight_gb_h, idle.tight_gb_h);
        let h = hints(&r, &[]);
        assert!(h[0].text.contains("Tests (4.0 GB), Idle (3.0 GB)"), "{h:?}");
    }

    #[test]
    fn a_gap_in_history_is_not_counted_as_holding_memory() {
        let mut pts: Vec<Point> = (0..30).map(|i| point(i * 60, G, 0.0, &[("A", G)])).collect();
        // The daemon was off for ten hours.
        pts.extend((0..30).map(|i| point(36_000 + i * 60, G, 0.0, &[("A", G)])));
        let r = report(&pts);
        assert!(r.hours < 1.1, "{}", r.hours);
        assert!(r.groups[0].gb_h < 1.1);
    }

    #[test]
    fn old_lines_without_pressure_are_left_out_of_pressure_hours() {
        let mut pts: Vec<Point> = (0..30).map(|i| Point { tight: None, ..point(i * 60, G, 0.0, &[("A", G)]) }).collect();
        pts.extend((30..60).map(|i| point(i * 60, G, 1.0, &[("A", G)])));
        let r = report(&pts);
        assert!((r.tight_known_hours - 0.5).abs() < 0.02, "{}", r.tight_known_hours);
        assert!((r.tight_hours - 0.5).abs() < 0.02);
    }

    #[test]
    fn cpu_while_saturated_names_who_used_it() {
        // 10 cores; for 30 of 60 minutes the Mac runs at 9.5 cores, 8 of them "Tests".
        let pts: Vec<Point> = (0..60)
            .map(|i| {
                let busy = (15..45).contains(&i);
                let mut p = point(i * 60, G, 0.0, &[]);
                p.cpu = if busy { 9.5 } else { 1.0 };
                p.g = vec![
                    ("devtool".into(), "Tests".into(), if busy { 8.0 } else { 0.0 }, G),
                    ("app".into(), "Chrome".into(), 0.5, 2 * G),
                ];
                p
            })
            .collect();
        let r = report(&pts);
        assert!((r.saturated_hours - 0.5).abs() < 0.02, "{}", r.saturated_hours);
        let tests = r.groups.iter().find(|g| g.label == "Tests").unwrap();
        assert!((tests.core_h - 4.0).abs() < 0.05, "{}", tests.core_h);
        assert!((tests.sat_core_h - 4.0).abs() < 0.05);
        assert_eq!(tests.peak_cores, 8.0);
        let h = hints(&r, &[]);
        let sat = h.iter().find(|h| h.text.starts_with("The CPU was saturated")).expect("saturation hint");
        assert!(sat.text.contains("Tests (4.0 core-h), Chrome (0.2 core-h)"), "{}", sat.text);
    }

    #[test]
    fn docker_extra_is_what_the_vm_holds_beyond_its_containers() {
        let pts: Vec<Point> = (0..60)
            .map(|i| Point {
                t: i * 60,
                g: vec![("vm".into(), "Docker".into(), 0.5, 10 * G)],
                dk: vec![("db".into(), "postgres:17".into(), 0.1, 2 * G), ("cache".into(), "redis:7".into(), 0.0, G)],
                dkm: Some(3 * G),
                ..Default::default()
            })
            .collect();
        let r = report(&pts);
        let d = r.docker.as_ref().unwrap();
        assert_eq!(d.extra_avg, 7 * G);
        assert!((d.vm_gb_h - 10.0).abs() < 0.2 && (d.containers_gb_h - 3.0).abs() < 0.1, "{d:?}");
        assert_eq!(r.containers[0].name, "db");
        assert_eq!(r.containers[0].avg, 2 * G);
        let h = hints(&r, &[]);
        assert_eq!(h[0].action.as_deref(), Some("docker-release"), "{h:?}");
        assert!(h[0].text.contains("7.0 GB more than its containers"), "{}", h[0].text);
    }

    #[test]
    fn costs_add_up_runs_of_the_same_work_and_name_the_heavy_ones() {
        use prism_core::sessions::Flag;
        let flag = |id: &str| Flag { id: id.into(), level: "high".into(), text: String::new() };
        let run = |cpu: f64, peak: u64, flags: Vec<Flag>| Session {
            kind: Kind::Command,
            label: "vitest run".into(),
            project: Some("shop".into()),
            observed: 600.0,
            cpu_s: cpu,
            avg_mem: G,
            peak_mem: peak,
            end: Some(1000),
            last: 1000,
            flags,
            ..Default::default()
        };
        let other = Session { label: "cargo build".into(), cpu_s: 100.0, ..run(0.0, G, vec![]) };
        let list = vec![run(3600.0, 6 * G, vec![flag("cause"), flag("squeeze")]), run(1800.0, 2 * G, vec![flag("cause")]), run(0.0, G, vec![]), other];
        let c = costs(&list);
        assert_eq!(c[0].label, "vitest run");
        assert_eq!(c[0].runs, 3);
        assert!((c[0].core_h - 1.5).abs() < 1e-9);
        assert_eq!(c[0].peak_mem, 6 * G);
        assert_eq!(c[0].avg_peak_mem, 3 * G);
        assert_eq!((c[0].saturated_runs, c[0].squeeze_runs), (2, 1));
        assert!((c[0].gb_h - 0.5).abs() < 0.01, "{}", c[0].gb_h);
        let h = hints(&Usage::default(), &c);
        assert!(h.iter().any(|h| h.text.contains("“vitest run” in shop saturated the CPU in 2 of 3 runs")), "{h:?}");
        assert!(h.iter().any(|h| h.text.contains("squeezed memory in 1 of 3 runs (peak 6.0 GB)")), "{h:?}");
        assert!(!h.iter().any(|h| h.text.contains("cargo build")));
        assert!(h.iter().any(|h| h.text.starts_with("Commands with the biggest memory peaks: “vitest run” in shop (6.0 GB)")), "{h:?}");

        // A helper that saturated the Mac for seconds is not worth a line.
        let blip = Session { label: "spin".into(), cpu_s: 60.0, peak_mem: 2 << 20, flags: vec![flag("cause")], ..run(0.0, 0, vec![]) };
        let h = hints(&Usage::default(), &costs(&[blip.clone(), blip]));
        assert!(h.is_empty(), "{h:?}");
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
        let r = super::usage(&points, 0, u64::MAX, 10);
        let tight_points = pattern.iter().filter(|&&l| l >= 1).count() as f64;
        assert_eq!(s.tight_s, tight_points * 5.0);
        assert!((r.tight_hours * 3600.0 - s.tight_s).abs() < 18.0, "history {} h, session {} s", r.tight_hours, s.tight_s);
    }
}
