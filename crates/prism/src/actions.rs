//! Actions with a mandatory preview.
//!
//! Every request without `"confirm": true` only returns what would happen. With
//! `"confirm": true` it runs and appends a line to `actions.log`. System and
//! root-owned processes are never touched.

use std::io::Write;
use std::time::{Duration, Instant};

use prism_core::classify::Category;
use prism_core::docker::Docker;
use prism_core::snapshot::{Snapshot, now};
use serde_json::{Value, json};

struct Item {
    kind: &'static str,
    id: String,
    label: String,
}

pub fn handle(params: &Value, snap: &Snapshot) -> anyhow::Result<Value> {
    let action = params.get("action").and_then(Value::as_str).unwrap_or("");
    let confirm = params.get("confirm").and_then(Value::as_bool).unwrap_or(false);
    let items = plan(action, params, snap)?;
    anyhow::ensure!(!items.is_empty(), "nothing to do");

    let preview: Vec<Value> = items.iter().map(|i| json!({ "kind": i.kind, "id": i.id, "label": i.label })).collect();
    if !confirm {
        return Ok(json!({ "action": action, "preview": preview, "confirm_required": true }));
    }

    let docker = Docker::detect();
    let mut results = Vec::new();
    for it in &items {
        let r = match it.kind {
            "process" => kill_tree(it.id.parse()?),
            "container" => match &docker {
                Some(d) => d.remove(&it.id),
                None => Err(anyhow::anyhow!("Docker is not reachable")),
            },
            "path" => trash(&it.id),
            "engine" => restart_docker_desktop(),
            // Listed in the preview so it is clear what happens to them; nothing to do one by one.
            "note" => Ok(()),
            _ => Err(anyhow::anyhow!("unknown item kind")),
        };
        results.push(json!({ "id": it.id, "label": it.label, "ok": r.is_ok(), "error": r.err().map(|e| e.to_string()) }));
    }
    audit(action, &results);
    Ok(json!({ "action": action, "results": results }))
}

fn plan(action: &str, p: &Value, snap: &Snapshot) -> anyhow::Result<Vec<Item>> {
    let procs = || snap.groups.iter().flat_map(|g| g.procs.iter().map(move |pr| (g, pr)));
    let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Ok(match action {
        "kill" => {
            let pid = p.get("pid").and_then(Value::as_i64).unwrap_or(0) as i32;
            let (g, pr) = procs().find(|(_, pr)| pr.pid == pid).ok_or_else(|| anyhow::anyhow!("process {pid} not found"))?;
            anyhow::ensure!(g.category != Category::System, "macOS processes are not touched");
            vec![Item { kind: "process", id: pid.to_string(), label: with_children(&format!("{} ({})", pr.name, g.label), pid) }]
        }
        "kill-group" => {
            let label = s("label");
            procs()
                .filter(|(g, _)| g.label == label && g.category != Category::System)
                .map(|(g, pr)| Item { kind: "process", id: pr.pid.to_string(), label: format!("{} ({})", pr.name, g.label) })
                .collect()
        }
        "orphans" => procs()
            .filter(|(_, pr)| pr.orphan)
            .map(|(g, pr)| Item { kind: "process", id: pr.pid.to_string(), label: format!("{} ({})", pr.name, g.label) })
            .collect(),
        "remove-container" => {
            let id = s("id");
            let c = snap.docker.containers.iter().find(|c| c.id == id || c.name == id).ok_or_else(|| anyhow::anyhow!("container not found"))?;
            vec![Item { kind: "container", id: c.id.clone(), label: format!("{} ({})", c.name, c.image) }]
        }
        "leftover-containers" => snap
            .docker
            .containers
            .iter()
            .filter(|c| c.is_leftover_candidate())
            .map(|c| Item { kind: "container", id: c.id.clone(), label: format!("{} ({}, {})", c.name, c.image, c.status) })
            .collect(),
        "trash" => {
            let path = s("path");
            let home = std::env::var("HOME").unwrap_or_default();
            anyhow::ensure!(!home.is_empty() && path.starts_with(&format!("{home}/")), "only files inside your home folder");
            anyhow::ensure!(std::path::Path::new(&path).exists(), "path does not exist");
            vec![Item { kind: "path", id: path.clone(), label: path }]
        }
        "docker-release" => {
            let d = Docker::detect().ok_or_else(|| anyhow::anyhow!("Docker is not reachable"))?;
            anyhow::ensure!(is_docker_desktop(d.socket()), "only Docker Desktop can be restarted from Prism");
            let gb = |b: u64| b as f64 / (1u64 << 30) as f64;
            let free = snap.docker.vm_mem.saturating_sub(snap.docker.containers_mem);
            let mut out = vec![Item {
                kind: "engine",
                id: "docker-desktop".into(),
                label: format!("Restart Docker's VM: gives back about {:.1} GB it is holding (takes about a minute)", gb(free)),
            }];
            for c in snap.docker.containers.iter().filter(|c| c.state == "running") {
                let policy = d.restart_policy(&c.id).unwrap_or_else(|_| "no".into());
                let after = if policy == "no" { "stops and stays stopped (no restart policy)" } else { "stops, then starts again by itself" };
                out.push(Item { kind: "note", id: c.id.clone(), label: format!("{}: {after}", c.name) });
            }
            out
        }
        other => anyhow::bail!("unknown action '{other}'"),
    })
}

/// Everything a process started, children first-level and below, read live.
pub fn descendants(pid: i32) -> Vec<i32> {
    let procs = prism_core::sampler::Sampler::new().sample();
    let mut out = Vec::new();
    let mut frontier = vec![pid];
    while let Some(p) = frontier.pop() {
        for c in procs.iter().filter(|x| x.ppid == p && x.pid != pid) {
            if !out.contains(&c.pid) {
                out.push(c.pid);
                frontier.push(c.pid);
            }
        }
    }
    out
}

fn with_children(label: &str, pid: i32) -> String {
    match descendants(pid).len() {
        0 => label.to_string(),
        1 => format!("{label} and 1 process it started"),
        n => format!("{label} and {n} processes it started"),
    }
}

/// Stops a process and everything it started, so nothing is left running.
/// SIGTERM first; SIGKILL for whatever is still alive after 3 seconds.
fn kill_tree(pid: i32) -> anyhow::Result<()> {
    let me = std::process::id() as i32;
    anyhow::ensure!(pid > 1 && pid != me, "refusing to signal pid {pid}");
    let kids: Vec<i32> = descendants(pid).into_iter().filter(|&k| k > 1 && k != me).collect();
    // SAFETY: plain signal calls.
    unsafe {
        if libc::kill(pid, libc::SIGTERM) != 0 {
            anyhow::bail!("{}", std::io::Error::last_os_error());
        }
        for &k in &kids {
            libc::kill(k, libc::SIGTERM);
        }
    }
    let all: Vec<i32> = std::iter::once(pid).chain(kids).collect();
    let alive = |p: &i32| unsafe { libc::kill(*p, 0) == 0 };
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) {
        if !all.iter().any(alive) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    for p in all.iter().filter(|p| alive(p)) {
        unsafe { libc::kill(*p, libc::SIGKILL) };
    }
    Ok(())
}

fn is_docker_desktop(socket: &std::path::Path) -> bool {
    socket.ends_with(".docker/run/docker.sock") && std::path::Path::new("/Applications/Docker.app").exists()
}

/// Asks Docker Desktop to restart, which hands its VM's memory back to macOS.
/// Runs in the background: the restart takes longer than a request should wait.
fn restart_docker_desktop() -> anyhow::Result<()> {
    let docker = ["/usr/local/bin/docker", "/opt/homebrew/bin/docker", "/Applications/Docker.app/Contents/Resources/bin/docker"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())
        .ok_or_else(|| anyhow::anyhow!("the docker command was not found"))?;
    let child = std::process::Command::new(docker)
        .args(["desktop", "restart"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    // Reap it when it finishes, so no zombie is left behind.
    let mut child = child;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Moves to the user's Trash (recoverable), never deletes.
fn trash(path: &str) -> anyhow::Result<()> {
    let home = std::env::var("HOME")?;
    let src = std::path::Path::new(path);
    let name = src.file_name().ok_or_else(|| anyhow::anyhow!("bad path"))?;
    let mut dst = std::path::PathBuf::from(&home).join(".Trash").join(name);
    if dst.exists() {
        dst = dst.with_file_name(format!("{} {}", name.to_string_lossy(), now()));
    }
    std::fs::rename(src, &dst)?;
    Ok(())
}

fn audit(action: &str, results: &[Value]) {
    let line = json!({ "t": now(), "action": action, "results": results });
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::daemon::data_dir().join("actions.log")) {
        let _ = writeln!(f, "{line}");
    }
}
