//! `prism bridge`: serves the built UI and relays its calls to the daemon over HTTP,
//! so the real interface can be driven in a browser by end-to-end tests.
//!
//! Development and testing only. It listens on 127.0.0.1, and every call must carry
//! the token given on the command line in an `X-Prism-Token` header. Other web pages
//! cannot send that header to it (the browser would need a CORS preflight, which is
//! never answered), so they cannot reach the daemon through it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let port: u16 = opt("--port").and_then(|p| p.parse().ok()).unwrap_or(4720);
    let dir = PathBuf::from(opt("--dir").unwrap_or_else(|| "app/dist".into()));
    let token = opt("--token").ok_or_else(|| anyhow::anyhow!("prism bridge needs --token"))?;
    anyhow::ensure!(token.len() >= 16, "the token must be at least 16 characters");
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    eprintln!("prism bridge: http://127.0.0.1:{port}/?token=… serving {}", dir.display());
    for conn in listener.incoming().flatten() {
        let dir = dir.clone();
        let token = token.clone();
        std::thread::spawn(move || {
            let _ = serve(conn, &dir, &token);
        });
    }
    Ok(())
}

fn serve(mut conn: TcpStream, dir: &Path, token: &str) -> std::io::Result<()> {
    let mut reader = BufReader::new(conn.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
    let mut length = 0usize;
    let mut given = String::new();
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        let (k, v) = h.split_once(':').unwrap_or((&h, ""));
        match k.trim().to_ascii_lowercase().as_str() {
            "content-length" => length = v.trim().parse().unwrap_or(0),
            "x-prism-token" => given = v.trim().to_string(),
            _ => {}
        }
    }
    let mut body = vec![0u8; length.min(1 << 20)];
    reader.read_exact(&mut body)?;

    if method == "POST" && path == "/rpc" {
        if given != token {
            return respond(&mut conn, 403, "text/plain", b"forbidden");
        }
        let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let name = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);
        let reply = match crate::daemon::request(name, params) {
            Some(Ok(result)) => json!({ "result": result }),
            Some(Err(e)) => json!({ "error": e.to_string() }),
            None => json!({ "error": "Prism's background service is not running" }),
        };
        return respond(&mut conn, 200, "application/json", reply.to_string().as_bytes());
    }
    if method != "GET" {
        return respond(&mut conn, 405, "text/plain", b"method not allowed");
    }
    // Static files from the built UI; anything unknown is the app itself.
    let rel = path.split(['?', '#']).next().unwrap_or("/").trim_start_matches('/');
    let file = if rel.is_empty() || rel.contains("..") { dir.join("index.html") } else { dir.join(rel) };
    let file = if file.is_file() { file } else { dir.join("index.html") };
    let bytes = std::fs::read(&file)?;
    let kind = match file.extension().and_then(|e| e.to_str()) {
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        _ => "text/html; charset=utf-8",
    };
    respond(&mut conn, 200, kind, &bytes)
}

fn respond(conn: &mut TcpStream, status: u16, kind: &str, body: &[u8]) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        403 => "Forbidden",
        _ => "Method Not Allowed",
    };
    write!(conn, "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len())?;
    conn.write_all(body)
}
