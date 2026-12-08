//! Talks to a running `prism daemon` over its unix socket.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

pub fn data_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Library/Application Support/Prism")
}

pub fn socket_path() -> PathBuf {
    data_dir().join("prismd.sock")
}

/// One request, one reply. `None` when no daemon is running.
pub fn request(method: &str, params: Value) -> Option<anyhow::Result<Value>> {
    let mut s = UnixStream::connect(socket_path()).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    let req = json!({ "id": 1, "method": method, "params": params });
    let mut bytes = serde_json::to_vec(&req).ok()?;
    bytes.push(b'\n');
    s.write_all(&bytes).ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    let v: Value = match serde_json::from_str(&line) {
        Ok(v) => v,
        Err(e) => return Some(Err(e.into())),
    };
    Some(match v.get("error").and_then(Value::as_str) {
        Some(e) => Err(anyhow::anyhow!("{e}")),
        None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
    })
}
