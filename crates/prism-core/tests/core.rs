//! Tests of the library against the live machine (macOS only, like Prism itself).

use std::time::Duration;

use prism_core::classify::{Category, RulePack};
use prism_core::docker::Container;
use prism_core::snapshot::Collector;
use prism_core::{ports, sampler::Sampler, system};

#[test]
fn sampler_sees_this_process_with_real_memory() {
    let mut s = Sampler::new();
    let procs = s.sample();
    let me = std::process::id() as i32;
    let p = procs.iter().find(|p| p.pid == me).expect("own process in the sample");
    assert!(p.mem > 1 << 20, "phys_footprint should be at least 1 MB");
    assert!(p.start > 1_600_000_000);
    assert!(procs.len() > 20, "a Mac runs more than 20 processes");
}

#[test]
fn cpu_is_measured_in_cores_never_above_the_machine() {
    let mut s = Sampler::new();
    s.sample();
    // Burn one core for a moment so there is something to measure.
    let t = std::time::Instant::now();
    let mut x = 0u64;
    while t.elapsed() < Duration::from_millis(400) {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
    }
    std::hint::black_box(x);
    let procs = s.sample();
    let me = procs.iter().find(|p| p.pid == std::process::id() as i32).unwrap();
    assert!(me.cores > 0.3 && me.cores <= 1.5, "one busy thread is about one core, got {}", me.cores);
    let m = system::machine();
    let total: f64 = procs.iter().map(|p| p.cores).sum();
    assert!(total <= m.cores as f64 * 1.1, "sum of cores {total} exceeds the machine");
}

#[test]
fn machine_totals_add_up() {
    let m = system::memory();
    assert!(m.total > 1 << 30);
    assert!(m.used <= m.total);
    assert_eq!(m.used, m.app + m.wired + m.compressed, "used = app + wired + compressed, like Activity Monitor");
    let d = system::disk();
    assert!(d.total > 0 && d.used + d.free <= d.total + (1 << 30));
}

#[test]
fn ports_are_read_without_lsof_and_know_their_reach() {
    let local = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let open = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let me = std::process::id() as i32;
    let found = ports::listening(me);
    let lp = local.local_addr().unwrap().port();
    let op = open.local_addr().unwrap().port();
    let l = found.iter().find(|x| x.port == lp).expect("loopback listener");
    let o = found.iter().find(|x| x.port == op).expect("open listener");
    assert!(!l.public && l.addr == "127.0.0.1");
    assert!(o.public);
    drop(local);
    assert!(!ports::listening(me).iter().any(|x| x.port == lp), "closed ports disappear");
}

#[test]
fn snapshot_accounts_for_everything_and_lists_ports_with_owners() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut c = Collector::new(RulePack::builtin());
    c.collect();
    std::thread::sleep(Duration::from_millis(300));
    let s = c.collect();

    let in_groups: usize = s.groups.iter().map(|g| g.count).sum();
    assert_eq!(in_groups, s.process_count, "every process lands in exactly one group");
    let in_cats: usize = s.categories.iter().map(|c| c.count).sum();
    assert_eq!(in_cats, s.process_count);
    assert!(s.cpu.busy <= s.cpu.cores as f64);

    let row = s.ports.iter().find(|r| r.port == port).expect("our port in the snapshot");
    assert_eq!(row.pid, std::process::id() as i32);
    assert!(!row.public && row.mem > 0);
    // Rows are unique per (port, pid) and sorted by port.
    assert!(s.ports.windows(2).all(|w| (w[0].port, w[0].pid) < (w[1].port, w[1].pid)));
    assert!(s.own.tick_ms < 1000.0, "a sample must stay cheap, took {} ms", s.own.tick_ms);
}

#[test]
fn macos_itself_is_never_offered_for_cleanup() {
    let mut c = Collector::new(RulePack::builtin());
    let s = c.collect();
    let launchd = s.groups.iter().flat_map(|g| g.procs.iter().map(move |p| (g, p))).find(|(_, p)| p.pid == 1);
    if let Some((g, p)) = launchd {
        assert_eq!(g.category, Category::System);
        assert!(!p.orphan);
    }
    for g in &s.groups {
        if g.category == Category::System {
            assert!(g.procs.iter().all(|p| !p.orphan), "system processes are never orphans");
        }
    }
}

fn container(name: &str, compose: Option<&str>, labels: &[&str]) -> Container {
    serde_json::from_value(serde_json::json!({
        "id": name, "name": name, "image": "postgres:16", "state": "running", "status": "Up",
        "health": null, "created": 0, "ports": [], "compose_project": compose,
        "labels": labels.iter().map(|l| (l.to_string(), "true".to_string())).collect::<std::collections::HashMap<_, _>>(),
        "cores": null, "mem": null
    }))
    .unwrap()
}

#[test]
fn leftover_containers_are_test_or_throwaway_ones_only() {
    assert!(container("flamboyant_fermat", None, &[]).is_leftover_candidate(), "docker's random name, no compose");
    assert!(container("pg", None, &["org.testcontainers"]).is_leftover_candidate(), "made by testcontainers");
    assert!(!container("flamboyant_fermat", Some("shop"), &[]).is_leftover_candidate(), "part of a compose project");
    assert!(!container("shop-db-1", None, &[]).is_leftover_candidate(), "named on purpose");
    assert!(!container("my_db_2", None, &[]).is_leftover_candidate());
    assert!(!container("Big_Name", None, &[]).is_leftover_candidate());
}
