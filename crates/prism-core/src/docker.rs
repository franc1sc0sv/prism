//! Minimal Docker Engine API client over the unix socket.
//!
//! Works with any engine that speaks the Docker API: Docker Desktop, OrbStack,
//! Colima, Rancher Desktop, Podman (docker-compatible socket). Every call has a
//! short timeout so a stuck engine can never stall Prism.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    /// "running", "exited", "paused", "created"…
    pub state: String,
    /// Docker's human status, e.g. "Up 3 minutes (unhealthy)".
    pub status: String,
    pub health: Option<String>,
    pub created: i64,
    pub ports: Vec<PortMap>,
    pub compose_project: Option<String>,
    pub labels: std::collections::BTreeMap<String, String>,
    /// Filled by `stats()` only when asked: cores and bytes.
    pub cores: Option<f64>,
    pub mem: Option<u64>,
}

/// A container's CPU counters and memory at one moment.
#[derive(Debug, Clone, Copy, Default)]
pub struct Usage {
    /// CPU time used by the container, in nanoseconds.
    pub cpu: u64,
    /// CPU time of the whole VM, in nanoseconds (all its cores).
    pub system: u64,
    pub ncpu: u32,
    /// Memory in use, without file cache it can drop.
    pub mem: u64,
}

impl Usage {
    /// Cores used between `before` and now.
    pub fn cores_since(&self, before: &Usage) -> f64 {
        let cpu = self.cpu.saturating_sub(before.cpu) as f64;
        let sys = self.system.saturating_sub(before.system) as f64;
        if sys > 0.0 { cpu / sys * self.ncpu as f64 } else { 0.0 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortMap {
    pub host_port: u16,
    pub container_port: u16,
    pub host_ip: String,
}

pub struct Docker {
    socket: PathBuf,
}

impl Docker {
    /// Finds a reachable engine socket. Honors DOCKER_HOST=unix://… first.
    pub fn detect() -> Option<Self> {
        let home = std::env::var("HOME").unwrap_or_default();
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(h) = std::env::var("DOCKER_HOST")
            && let Some(p) = h.strip_prefix("unix://")
        {
            candidates.push(p.into());
        }
        for p in [
            format!("{home}/.docker/run/docker.sock"),
            format!("{home}/.orbstack/run/docker.sock"),
            format!("{home}/.colima/default/docker.sock"),
            format!("{home}/.rd/docker.sock"),
            format!("{home}/.local/share/containers/podman/machine/podman.sock"),
            "/var/run/docker.sock".into(),
        ] {
            candidates.push(p.into());
        }
        candidates.into_iter().find(|p| p.exists() && UnixStream::connect(p).is_ok()).map(|socket| Self { socket })
    }

    pub fn socket(&self) -> &std::path::Path {
        &self.socket
    }

    pub fn containers(&self) -> anyhow::Result<Vec<Container>> {
        let raw: Vec<RawContainer> = serde_json::from_slice(&self.get("/containers/json?all=1")?)?;
        Ok(raw.into_iter().map(Container::from).collect())
    }

    /// Counters for one running container, read without waiting for a second sample.
    /// CPU comes out as a rate by comparing two of these (see `Usage::cores_since`).
    pub fn usage(&self, id: &str) -> anyhow::Result<Usage> {
        let s: RawStats = serde_json::from_slice(&self.get(&format!("/containers/{id}/stats?stream=false&one-shot=true"))?)?;
        let cache = s.memory_stats.stats.as_ref().and_then(|m| m.inactive_file).unwrap_or(0);
        Ok(Usage {
            cpu: s.cpu_stats.cpu_usage.total_usage,
            system: s.cpu_stats.system_cpu_usage,
            ncpu: s.cpu_stats.online_cpus.max(1),
            mem: s.memory_stats.usage.saturating_sub(cache),
        })
    }

    /// Memory the engine's Linux VM was given (Docker Desktop: Settings › Resources).
    pub fn vm_limit(&self) -> anyhow::Result<u64> {
        #[derive(Deserialize)]
        struct Info {
            #[serde(rename = "MemTotal", default)]
            mem_total: u64,
        }
        Ok(serde_json::from_slice::<Info>(&self.get("/info")?)?.mem_total)
    }

    /// One-shot stats for one container. This is the expensive call: use only while
    /// the user is looking at containers.
    pub fn stats(&self, id: &str) -> anyhow::Result<(f64, u64)> {
        let s: RawStats = serde_json::from_slice(&self.get(&format!("/containers/{id}/stats?stream=false&one-shot=true"))?)?;
        let cpu_delta = s.cpu_stats.cpu_usage.total_usage.saturating_sub(s.precpu_stats.cpu_usage.total_usage) as f64;
        let sys_delta = s.cpu_stats.system_cpu_usage.saturating_sub(s.precpu_stats.system_cpu_usage) as f64;
        let ncpu = s.cpu_stats.online_cpus.max(1) as f64;
        let cores = if sys_delta > 0.0 { cpu_delta / sys_delta * ncpu } else { 0.0 };
        let cache = s.memory_stats.stats.as_ref().and_then(|m| m.inactive_file).unwrap_or(0);
        Ok((cores, s.memory_stats.usage.saturating_sub(cache)))
    }

    pub fn stop(&self, id: &str) -> anyhow::Result<()> {
        self.request("POST", &format!("/containers/{id}/stop?t=10"), Duration::from_secs(20)).map(|_| ())
    }

    pub fn remove(&self, id: &str) -> anyhow::Result<()> {
        self.request("DELETE", &format!("/containers/{id}?force=1&v=1"), Duration::from_secs(20)).map(|_| ())
    }

    fn get(&self, path: &str) -> anyhow::Result<Vec<u8>> {
        self.request("GET", path, Duration::from_secs(3))
    }

    /// HTTP/1.1 over the socket with `Connection: close`; handles chunked bodies.
    fn request(&self, method: &str, path: &str, timeout: Duration) -> anyhow::Result<Vec<u8>> {
        let mut s = UnixStream::connect(&self.socket)?;
        s.set_read_timeout(Some(timeout))?;
        s.set_write_timeout(Some(timeout))?;
        write!(s, "{method} {path} HTTP/1.1\r\nHost: docker\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")?;
        let mut r = BufReader::new(s);
        let mut status = String::new();
        r.read_line(&mut status)?;
        let code: u16 = status.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let mut chunked = false;
        loop {
            let mut h = String::new();
            r.read_line(&mut h)?;
            let h = h.trim_end();
            if h.is_empty() {
                break;
            }
            if h.to_ascii_lowercase().starts_with("transfer-encoding:") && h.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
        }
        let mut body = Vec::new();
        if chunked {
            loop {
                let mut size = String::new();
                r.read_line(&mut size)?;
                let n = usize::from_str_radix(size.trim(), 16).unwrap_or(0);
                if n == 0 {
                    break;
                }
                let mut chunk = vec![0; n];
                r.read_exact(&mut chunk)?;
                body.extend_from_slice(&chunk);
                let mut crlf = [0; 2];
                r.read_exact(&mut crlf)?;
            }
        } else {
            r.read_to_end(&mut body)?;
        }
        if !(200..300).contains(&code) {
            anyhow::bail!("docker {method} {path}: HTTP {code}: {}", String::from_utf8_lossy(&body).trim());
        }
        Ok(body)
    }
}

impl Container {
    /// Docker's auto-generated names look like `adjective_surname`. Combined with no
    /// Compose project, that usually means a container created by a script or test.
    pub fn has_random_name(&self) -> bool {
        let parts: Vec<&str> = self.name.split('_').collect();
        parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase()))
    }

    /// Created by a test framework (testcontainers sets this label on everything it starts).
    pub fn from_test_tool(&self) -> bool {
        self.labels.keys().any(|k| k.starts_with("org.testcontainers"))
    }

    pub fn is_leftover_candidate(&self) -> bool {
        self.from_test_tool() || (self.compose_project.is_none() && self.has_random_name())
    }

    fn test_session(&self) -> Option<&str> {
        self.labels.get("org.testcontainers.session-id").map(String::as_str)
    }
}

/// Containers that look left over, among all of them. A testcontainers session whose
/// reaper (Ryuk) is still running belongs to a test run that is still going: Ryuk removes
/// those containers seconds after the run ends, so they are not leftovers (and removing
/// them would break the run).
pub fn leftovers(all: &[Container]) -> Vec<&Container> {
    let live_sessions: std::collections::HashSet<&str> = all
        .iter()
        .filter(|c| c.state == "running" && c.labels.get("org.testcontainers.ryuk").is_some_and(|v| v == "true"))
        .filter_map(Container::test_session)
        .collect();
    all.iter()
        .filter(|c| c.is_leftover_candidate())
        .filter(|c| c.test_session().is_none_or(|s| !live_sessions.contains(s)))
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawContainer {
    id: String,
    #[serde(default)]
    names: Vec<String>,
    image: String,
    state: String,
    status: String,
    created: i64,
    #[serde(default)]
    ports: Vec<RawPort>,
    #[serde(default)]
    labels: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawPort {
    #[serde(rename = "IP", default)]
    ip: String,
    private_port: u16,
    #[serde(default)]
    public_port: Option<u16>,
}

impl From<RawContainer> for Container {
    fn from(r: RawContainer) -> Self {
        let labels = r.labels.unwrap_or_default();
        let health = ["(healthy)", "(unhealthy)", "(health: starting)"]
            .iter()
            .find(|h| r.status.contains(*h))
            .map(|h| h.trim_matches(|c| c == '(' || c == ')').replace("health: ", ""));
        let mut ports: Vec<PortMap> = r
            .ports
            .into_iter()
            .filter_map(|p| Some(PortMap { host_port: p.public_port?, container_port: p.private_port, host_ip: p.ip }))
            .collect();
        ports.sort_by_key(|p| (p.host_port, p.container_port));
        ports.dedup_by_key(|p| (p.host_port, p.container_port));
        Container {
            id: r.id.chars().take(12).collect(),
            name: r.names.first().map(|n| n.trim_start_matches('/').to_string()).unwrap_or_default(),
            image: r.image,
            state: r.state,
            status: r.status,
            health,
            created: r.created,
            ports,
            compose_project: labels.get("com.docker.compose.project").cloned(),
            labels,
            cores: None,
            mem: None,
        }
    }
}

#[derive(Deserialize)]
struct RawStats {
    cpu_stats: CpuStats,
    precpu_stats: CpuStats,
    memory_stats: MemStats,
}

#[derive(Deserialize, Default)]
struct CpuStats {
    #[serde(default)]
    cpu_usage: CpuUsage,
    #[serde(default)]
    system_cpu_usage: u64,
    #[serde(default)]
    online_cpus: u32,
}

#[derive(Deserialize, Default)]
struct CpuUsage {
    #[serde(default)]
    total_usage: u64,
}

#[derive(Deserialize, Default)]
struct MemStats {
    #[serde(default)]
    usage: u64,
    #[serde(default)]
    stats: Option<MemDetail>,
}

#[derive(Deserialize, Default)]
struct MemDetail {
    inactive_file: Option<u64>,
}

#[cfg(test)]
mod usage_tests {
    use super::Usage;

    #[test]
    fn cpu_counters_become_cores_used_between_two_reads() {
        // The VM had 4 cores; over 1 s of its time (4 s of CPU), the container used 2 s.
        let before = Usage { cpu: 10_000_000_000, system: 100_000_000_000, ncpu: 4, mem: 0 };
        let now = Usage { cpu: 12_000_000_000, system: 104_000_000_000, ncpu: 4, mem: 0 };
        assert!((now.cores_since(&before) - 2.0).abs() < 1e-9);
        // No time passed, or the counters went back (engine restarted): nothing, not garbage.
        assert_eq!(now.cores_since(&now), 0.0);
        assert_eq!(before.cores_since(&now), 0.0);
    }
}
