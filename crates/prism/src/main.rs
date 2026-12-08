//! `prism` — one binary for the daemon, the CLI and the MCP server.
mod render;

use std::time::Duration;

use prism_core::classify::RulePack;
use prism_core::snapshot::Collector;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("top");
    match cmd {
        "top" | "json" | "services" | "agents" | "findings" => {
            let snap = one_shot();
            match cmd {
                "json" => println!("{}", serde_json::to_string_pretty(&snap)?),
                "services" => render::services(&snap),
                "agents" => render::agents(&snap),
                "findings" => render::findings(&snap),
                _ => render::top(&snap),
            }
        }
        "-h" | "--help" | "help" => help(),
        other => {
            eprintln!("prism: unknown command '{other}'\n");
            help();
            std::process::exit(2);
        }
    }
    Ok(())
}

/// Without a running daemon: sample twice, one second apart, to get CPU rates.
fn one_shot() -> prism_core::snapshot::Snapshot {
    let mut c = Collector::new(RulePack::builtin());
    c.start_docker(Duration::from_secs(30));
    c.collect();
    let start = std::time::Instant::now();
    std::thread::sleep(Duration::from_millis(1000));
    // Give Docker up to its request timeout for the first answer.
    while !c.docker_ready() && start.elapsed() < Duration::from_millis(3500) {
        std::thread::sleep(Duration::from_millis(100));
    }
    c.collect()
}

fn help() {
    println!(
        "prism — where your Mac's resources go

USAGE
  prism [command]

COMMANDS
  top        Machine totals and the biggest groups (default)
  services   Containers and local servers
  agents     AI agent sessions and what they started
  findings   Problems worth fixing
  json       Full snapshot as JSON"
    );
}
