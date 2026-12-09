//! Plain-text views for the terminal.
use prism_core::snapshot::Snapshot;

/// Memory, in binary units like Activity Monitor (24 GB of RAM shows as 24 GB).
pub fn gb(b: u64) -> String {
    let g = b as f64 / (1u64 << 30) as f64;
    if g >= 10.0 { format!("{g:.0} GB") } else if g >= 1.0 { format!("{g:.1} GB") } else { format!("{:.0} MB", b as f64 / (1u64 << 20) as f64) }
}

/// Disk, in decimal units like Finder.
pub fn dgb(b: u64) -> String {
    let g = b as f64 / 1e9;
    if g >= 10.0 { format!("{g:.0} GB") } else { format!("{g:.1} GB") }
}

fn bar(frac: f64, width: usize) -> String {
    let n = (frac.clamp(0.0, 1.0) * width as f64).round() as usize;
    format!("{}{}", "█".repeat(n), "·".repeat(width - n))
}

pub fn top(s: &Snapshot) {
    let m = &s.memory;
    println!("{} · {} cores · {}\n", s.machine.chip, s.machine.cores, gb(s.machine.mem_total));
    println!("  CPU     {:>5.1} of {} cores   {}", s.cpu.busy, s.cpu.cores, bar(s.cpu.busy / s.cpu.cores as f64, 24));
    println!("  Memory  {:>8} of {:<6}   {}   swap {}", gb(m.used), gb(m.total), bar(m.used as f64 / m.total.max(1) as f64, 24), gb(m.swap_used));
    println!("  Disk    {:>8} of {:<6}   {}   {} free", dgb(s.disk.used), dgb(s.disk.total), bar(s.disk.used as f64 / s.disk.total.max(1) as f64, 24), dgb(s.disk.free));
    println!("  Network {:>6.1} MB/s in · {:.1} MB/s out\n", s.net.rx_rate / 1e6, s.net.tx_rate / 1e6);
    println!("  {:<34} {:>7} {:>9}", "USING", "CORES", "MEMORY");
    for g in s.groups.iter().filter(|g| g.cores >= 0.01 || g.mem > 500_000_000).take(14) {
        let name = format!("{} · {}", g.category.title(), g.label);
        println!("  {:<34} {:>7.2} {:>9}", truncate(&name, 34), g.cores, gb(g.mem));
    }
    if !s.findings.is_empty() {
        println!();
        findings(s);
    }
    println!("\n  prism itself: {:.3} cores · {} · {:.1} ms per sample", s.own.cores, gb(s.own.mem), s.own.tick_ms);
}

pub fn findings(s: &Snapshot) {
    for f in &s.findings {
        let mark = match f.level.as_str() { "high" => "!!", "medium" => "! ", _ => "· " };
        println!("  {mark} {} {}", f.value, f.text);
    }
}

pub fn services(s: &Snapshot) {
    let d = &s.docker;
    let running = d.containers.iter().filter(|c| c.state == "running").count();
    println!("Docker: {} · {} running · {} total · VM {:.1} cores, {}", d.status, running, d.containers.len(), d.vm_cores, gb(d.vm_mem));
    for c in d.containers.iter().filter(|c| c.state == "running").take(30) {
        let ports: Vec<String> = c.ports.iter().map(|p| format!(":{}", p.host_port)).collect();
        let flag = if c.is_leftover_candidate() { "leftover?" } else { "" };
        println!("  {:<32} {:<34} {:<10} {} {}", truncate(&c.name, 32), truncate(&c.image, 34), c.health.clone().unwrap_or_default(), ports.join(" "), flag);
    }
    println!("\nLocal:");
    for l in &s.local_services {
        let ports: Vec<String> = l.ports.iter().map(|p| format!(":{p}")).collect();
        println!("  {:<22} {:<26} {:>5.2} {:>8}  {}", truncate(&l.label, 22), truncate(&ports.join(" "), 26), l.cores, gb(l.mem), l.started_by);
    }
}

pub fn agents(s: &Snapshot) {
    for a in &s.agents {
        println!("{} · {} · {} · {:.2} cores · {}", a.label, a.project.clone().unwrap_or("-".into()), a.host, a.cores, gb(a.mem));
        let kids: Vec<String> = a.children.iter().map(|c| format!("{} ×{}", c.label, c.count)).collect();
        if !kids.is_empty() {
            println!("    {}", kids.join(", "));
        }
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n - 1).collect::<String>()) }
}

/// Recorded sessions: running first, then finished ones, with their flags.
pub fn sessions(list: &[prism_core::sessions::Session]) {
    use prism_core::sessions::{Kind, core_time};
    if list.is_empty() {
        println!("No sessions recorded yet. Prism records them while its daemon runs.");
        return;
    }
    println!("  {:<8} {:<34} {:>9} {:>14} {:>9} {:>6}", "KIND", "SESSION", "TIME", "CPU", "PEAK MEM", "BUSY");
    for s in list {
        let kind = match s.kind {
            Kind::Agent => "agent",
            Kind::Command => "command",
            Kind::App => "app",
        };
        let name = match &s.project {
            Some(p) => format!("{} · {p}", s.label),
            None => s.label.clone(),
        };
        let time = if s.running() { "running".to_string() } else { short_dur(s.duration()) };
        println!(
            "  {:<8} {:<34} {:>9} {:>14} {:>9} {:>5.0}%",
            kind,
            truncate(&name, 34),
            time,
            core_time(s.cpu_s),
            gb(s.peak_mem),
            s.busy_share() * 100.0
        );
        for f in &s.flags {
            println!("           {} {}", if f.level == "high" { "!!" } else { "! " }, f.text);
        }
    }
    println!("\n  BUSY = share of the session during which the Mac's CPU was saturated.");
}

fn short_dur(s: f64) -> String {
    if s < 90.0 {
        format!("{s:.0} s")
    } else if s < 5400.0 {
        format!("{:.0} min", s / 60.0)
    } else {
        format!("{:.1} h", s / 3600.0)
    }
}
