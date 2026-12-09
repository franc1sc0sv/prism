//! One list of services, wherever they run: containers and local servers that
//! are the same kind of thing (a Postgres in Docker and a Postgres from Homebrew)
//! land in the same group.
//!
//! The name comes from the image (registry, namespace and tag stripped) or the
//! local process label. The kind comes from well-known protocol ports, which are
//! the same on every machine.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::docker::Container;
use crate::snapshot::LocalService;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceGroup {
    pub key: String,
    pub name: String,
    /// "database", "cache", "queue", "mail", "storage", "search", "web", "other"
    pub kind: String,
    pub containers: Vec<String>,
    pub local: Vec<i32>,
    pub running: usize,
    pub stopped: usize,
    pub unhealthy: usize,
    pub leftovers: usize,
    pub cores: f64,
    pub mem: u64,
}

/// Well-known ports → kind. These are protocol conventions, not machine facts.
fn kind_for_port(p: u16) -> Option<&'static str> {
    Some(match p {
        5432 | 3306 | 1433 | 1521 | 26257 | 27017 | 9042 | 8086 | 5984 | 7474 | 7687 | 8123 => "database",
        6379 | 11211 => "cache",
        5672 | 9092 | 4222 | 61616 | 1883 | 6650 => "queue",
        25 | 465 | 587 | 1025 | 2525 => "mail",
        9200 | 7700 | 8108 => "search",
        4566 | 4443 | 10000 | 9001 => "storage",
        80 | 443 | 3000 | 4000 | 5000 | 8000 | 8080 | 8443 => "web",
        _ => return None,
    })
}

fn kind_for_name(n: &str) -> Option<&'static str> {
    let n = n.to_lowercase();
    let has = |k: &[&str]| k.iter().any(|x| n.contains(x));
    Some(if has(&["postgres", "mysql", "mariadb", "mongo", "cockroach", "clickhouse", "cassandra", "scylla", "neo4j", "influx", "timescale", "supabase", "sqlserver", "mssql"]) {
        "database"
    } else if has(&["redis", "valkey", "memcache", "dragonfly", "keydb"]) {
        "cache"
    } else if has(&["rabbit", "kafka", "nats", "pulsar", "mosquitto", "redpanda", "activemq"]) {
        "queue"
    } else if has(&["mail", "smtp", "mailhog", "mailpit"]) {
        "mail"
    } else if has(&["elastic", "opensearch", "meili", "typesense", "solr"]) {
        "search"
    } else if has(&["minio", "localstack", "gcs", "azurite", "s3"]) {
        "storage"
    } else {
        return None;
    })
}

/// "ghcr.io/acme/fake-gcs-server:1.52" → "fake-gcs-server"
pub fn image_base(image: &str) -> String {
    let no_digest = image.split('@').next().unwrap_or(image);
    let last = no_digest.rsplit('/').next().unwrap_or(no_digest);
    last.split(':').next().unwrap_or(last).to_lowercase()
}

/// "fake-gcs-server" → "Fake GCS Server"; short words (≤3 letters) become upper case.
pub fn pretty(base: &str) -> String {
    base.split(['-', '_', '.'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            if w.len() <= 3 && w.chars().all(|c| c.is_ascii_alphabetic()) && !["app", "api", "web", "the"].contains(&w) {
                w.to_uppercase()
            } else {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn new_group(key: &str, name: String) -> ServiceGroup {
    ServiceGroup {
        key: key.to_string(),
        name,
        kind: "other".into(),
        containers: Vec::new(),
        local: Vec::new(),
        running: 0,
        stopped: 0,
        unhealthy: 0,
        leftovers: 0,
        cores: 0.0,
        mem: 0,
    }
}

pub fn group(containers: &[Container], local: &[LocalService]) -> Vec<ServiceGroup> {
    let mut map: BTreeMap<String, ServiceGroup> = BTreeMap::new();
    let leftover: std::collections::HashSet<&str> = crate::docker::leftovers(containers).into_iter().map(|c| c.id.as_str()).collect();

    for c in containers {
        let base = image_base(&c.image);
        // Postgres-like images (postgis, timescale…) share a key with a local Postgres.
        let key = canonical(&base);
        let g = map.entry(key.clone()).or_insert_with(|| new_group(&key, pretty(&key)));
        g.containers.push(c.id.clone());
        if c.state == "running" {
            g.running += 1;
        } else {
            g.stopped += 1;
        }
        g.unhealthy += (c.health.as_deref() == Some("unhealthy")) as usize;
        g.leftovers += leftover.contains(c.id.as_str()) as usize;
        g.cores += c.cores.unwrap_or(0.0);
        g.mem += c.mem.unwrap_or(0);
        if g.kind == "other" {
            g.kind = kind_for_name(&base)
                .or_else(|| c.ports.iter().find_map(|p| kind_for_port(p.container_port)))
                .unwrap_or("other")
                .into();
        }
    }
    for l in local {
        let key = canonical(&l.label);
        let g = map.entry(key.clone()).or_insert_with(|| new_group(&key, l.label.clone()));
        g.local.push(l.pid);
        g.running += 1;
        g.cores += l.cores;
        g.mem += l.mem;
        if g.kind == "other" {
            g.kind = kind_for_name(&l.label).or_else(|| l.ports.iter().find_map(|&p| kind_for_port(p))).unwrap_or("other").into();
        }
    }
    let mut v: Vec<ServiceGroup> = map.into_values().collect();
    v.sort_by(|a, b| b.running.cmp(&a.running).then(b.cores.total_cmp(&a.cores)));
    v
}

fn canonical(base: &str) -> String {
    let b = base.to_lowercase();
    for (k, v) in [("postgis", "postgres"), ("timescaledb", "postgres"), ("pgvector", "postgres"), ("postgresql", "postgres"), ("mariadb", "mysql"), ("valkey", "redis")] {
        if b.starts_with(k) {
            return v.into();
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(image_base("ghcr.io/acme/fake-gcs-server:1.52.2"), "fake-gcs-server");
        assert_eq!(image_base("postgres:17"), "postgres");
        assert_eq!(pretty("fake-gcs-server"), "Fake GCS Server");
        assert_eq!(pretty("stripe-mock"), "Stripe Mock");
        assert_eq!(canonical("postgresql@16"), "postgres");
    }
}
