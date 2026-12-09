//! `prism` — one binary for the daemon, the CLI and the MCP server.
mod actions;
mod bridge;
mod daemon;
mod report;
mod recordings;
mod render;
mod store;

use std::time::Duration;

use prism_core::classify::RulePack;
use prism_core::snapshot::Collector;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("top");
    match cmd {
        "daemon" => match args.get(1).map(String::as_str) {
            Some("install") => daemon::install()?,
            Some("uninstall") => daemon::uninstall()?,
            Some("status") => match daemon::request("stats", serde_json::Value::Null) {
                Some(r) => println!("{}", serde_json::to_string_pretty(&r?)?),
                None => println!("Prism daemon is not running. Start it with: prism daemon install"),
            },
            _ => {
                let parent = args.iter().position(|a| a == "--parent").and_then(|i| args.get(i + 1)).and_then(|p| p.parse().ok());
                daemon::run(parent)?
            }
        },
        "history" => {
            let mins: u64 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(60);
            let since = prism_core::snapshot::now().saturating_sub(mins * 60);
            match daemon::request("history", serde_json::json!({ "since": since })) {
                Some(r) => println!("{}", serde_json::to_string_pretty(&r?)?),
                None => anyhow::bail!("history needs the daemon: prism daemon install"),
            }
        }
        "report" | "memory" => {
            // prism report [hours] [--json]
            let hours: u64 = args.iter().skip(1).find_map(|a| a.parse().ok()).unwrap_or(24);
            let since = prism_core::snapshot::now().saturating_sub(hours * 3600);
            match daemon::request("report", serde_json::json!({ "since": since })) {
                Some(r) => {
                    let v = r?;
                    if args.iter().any(|a| a == "--json") {
                        println!("{}", serde_json::to_string_pretty(&v)?);
                    } else {
                        render::report(&v);
                    }
                }
                None => anyhow::bail!("the report needs the daemon: prism daemon install"),
            }
        }
        // Development and end-to-end tests: the built UI in a browser, talking to the daemon.
        "bridge" => bridge::run(&args[1..])?,
        "sessions" => {
            // prism sessions [hours] [--flagged] [--json]
            let hours: u64 = args.iter().skip(1).find_map(|a| a.parse().ok()).unwrap_or(24);
            let flagged = args.iter().any(|a| a == "--flagged");
            let since = prism_core::snapshot::now().saturating_sub(hours * 3600);
            match daemon::request("sessions", serde_json::json!({ "since": since, "flagged": flagged })) {
                Some(r) => {
                    let v = r?;
                    if args.iter().any(|a| a == "--json") {
                        println!("{}", serde_json::to_string_pretty(&v)?);
                    } else {
                        render::sessions(&serde_json::from_value::<Vec<prism_core::sessions::Session>>(v)?);
                    }
                }
                None => anyhow::bail!("session recordings need the daemon: prism daemon install"),
            }
        }
        "top" | "json" | "services" | "agents" | "findings" => {
            let snap = current();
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

/// The daemon's latest snapshot, or a local one-shot sample if it is not running.
fn current() -> prism_core::snapshot::Snapshot {
    if let Some(Ok(v)) = daemon::request("snapshot", serde_json::Value::Null)
        && let Ok(s) = serde_json::from_value::<prism_core::snapshot::Snapshot>(v)
        && s.ts > 0
    {
        return s;
    }
    one_shot()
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
  json       Full snapshot as JSON
  history N  Last N minutes of history (needs the daemon)
  report [hours] [--json]
             Where CPU and memory went over time: groups, containers, the
             commands in your projects, and what to fix (needs the daemon)
  sessions [hours] [--flagged] [--json]
             Recorded sessions (agents, commands, apps) with what they cost
             and what slowed them (needs the daemon)
  daemon     Run the background daemon in the foreground
  daemon install | uninstall | status"
    );
}
