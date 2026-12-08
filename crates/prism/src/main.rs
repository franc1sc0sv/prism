use prism_core::{classify::{group, Classifier, RulePack}, sampler::Sampler};
fn main() {
    let mut s = Sampler::new();
    let mut c = Classifier::new(RulePack::builtin());
    let t = std::time::Instant::now();
    let first = s.sample();
    c.classify(&mut s, first);
    let cold = t.elapsed();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let t = std::time::Instant::now();
    let raw = s.sample();
    let procs = c.classify(&mut s, raw);
    let warm = t.elapsed();
    println!("cold={cold:?} warm={warm:?} procs={}", procs.len());
    let mut by_cat: std::collections::BTreeMap<_, (f64, u64, usize)> = Default::default();
    for p in &procs { let e = by_cat.entry(p.category).or_default(); e.0 += p.info.cores; e.1 += p.info.mem; e.2 += 1; }
    for (k, (c, m, n)) in &by_cat { println!("{:<18} {:5.2} cores {:6.1} GB {:4}", k.title(), c, *m as f64 / 1e9, n); }
    println!("--- top groups");
    for g in group(&procs).iter().take(18) { println!("{:<18} {:<28} {:5.2} {:6.0}MB x{}", g.category.title(), g.label, g.cores, g.mem as f64/1e6, g.count); }
    println!("--- agents");
    for p in procs.iter().filter(|p| p.category == prism_core::classify::Category::Agent) { println!("{} {} app={:?} proj={:?}", p.info.pid, p.label, p.app, p.project); }
    println!("--- under agents"); 
    let mut n = std::collections::BTreeMap::<(i32, String), usize>::new();
    for p in procs.iter().filter(|p| p.agent.is_some()) { *n.entry((p.agent.unwrap(), format!("{}:{}", p.category.title(), p.label))).or_default() += 1; }
    for ((a, l), c) in n.iter().take(25) { println!("{a} {l} x{c}"); }
    println!("--- unclassified");
    for p in procs.iter().filter(|p| p.category == prism_core::classify::Category::Unclassified).take(15) { println!("{} {} {}", p.info.pid, p.info.name, p.info.path); }
    println!("orphans: {}", procs.iter().filter(|p| p.orphan).count());
}
