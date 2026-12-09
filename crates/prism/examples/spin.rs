//! A controllable workload for end-to-end tests: burns CPU, holds memory, listens on a
//! port, starts children or runs a shell command, then exits on its own.
//!
//! spin [--threads N] [--secs S] [--mem MB] [--listen HOST:PORT] [--children N]
//!      [--sh COMMAND] [--report FILE]
//!
//! --report appends this process's pid (and its children's) to FILE, one per line.
//! It is a normal, non-Apple executable, so tests can copy it under any name (a copy
//! named `claude` is seen as an AI agent session).

use std::io::Write;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let num = |name: &str, d: f64| opt(name).and_then(|v| v.parse().ok()).unwrap_or(d);
    let secs = num("--secs", 5.0);
    let until = Instant::now() + Duration::from_secs_f64(secs);
    let report = |pid: u32| {
        if let Some(path) = opt("--report") {
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
            writeln!(f, "{pid}").unwrap();
        }
    };
    report(std::process::id());

    let _listener = opt("--listen").map(|addr| std::net::TcpListener::bind(addr).expect("listen"));
    let mem = num("--mem", 0.0) as usize;
    let block: Vec<u8> = vec![1; mem << 20];
    std::hint::black_box(&block);

    let me = std::env::current_exe().unwrap();
    let mut kids: Vec<_> = (0..num("--children", 0.0) as u32)
        .map(|_| {
            let c = std::process::Command::new(&me).args(["--secs", &secs.to_string()]).spawn().unwrap();
            report(c.id());
            c
        })
        .collect();
    if let Some(cmd) = opt("--sh") {
        let _ = std::process::Command::new("/bin/sh").args(["-c", &cmd]).status();
    }

    let burners: Vec<_> = (0..num("--threads", 0.0) as u32)
        .map(|_| {
            std::thread::spawn(move || {
                let mut x: u64 = 1;
                while Instant::now() < until {
                    for _ in 0..100_000 {
                        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    }
                    std::hint::black_box(x);
                }
            })
        })
        .collect();
    for b in burners {
        b.join().unwrap();
    }
    if let Some(rest) = until.checked_duration_since(Instant::now()) {
        std::thread::sleep(rest);
    }
    for k in &mut kids {
        let _ = k.wait();
    }
}
