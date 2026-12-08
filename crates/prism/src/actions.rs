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
            "process" => kill(it.id.parse()?),
            "container" => match &docker {
                Some(d) => d.remove(&it.id),
                None => Err(anyhow::anyhow!("Docker is not reachable")),
            },
            "path" => trash(&it.id),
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
            vec![Item { kind: "process", id: pid.to_string(), label: format!("{} ({})", pr.name, g.label) }]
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
        other => anyhow::bail!("unknown action '{other}'"),
    })
}

/// SIGTERM first; SIGKILL only if it is still alive after 3 seconds.
fn kill(pid: i32) -> anyhow::Result<()> {
    anyhow::ensure!(pid > 1 && pid != std::process::id() as i32, "refusing to signal pid {pid}");
    // SAFETY: plain signal calls.
    unsafe {
        if libc::kill(pid, libc::SIGTERM) != 0 {
            anyhow::bail!("{}", std::io::Error::last_os_error());
        }
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(3) {
            if libc::kill(pid, 0) != 0 {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        libc::kill(pid, libc::SIGKILL);
    }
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
