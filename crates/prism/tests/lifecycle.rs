//! End-to-end tests against the real `prism` binary and real processes.
//!
//! Each test gets its own HOME under /tmp, so it has its own daemon socket and
//! history and never touches the user's Prism.
//!
//! The processes it plays with are this test binary itself, re-run in a "helper"
//! role (sleep, ignore SIGTERM, start children, leave a child behind). They are
//! ordinary non-Apple executables, like the user's own tools. (Copies of Apple's
//! /bin tools cannot be used: macOS kills them when run from another folder.)

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const PRISM: &str = env!("CARGO_BIN_EXE_prism");

struct Env {
    home: PathBuf,
    daemon: Option<Child>,
}

impl Env {
    fn new(tag: &str) -> Self {
        // Short path: unix socket paths are limited to 104 bytes.
        let home = PathBuf::from(format!("/tmp/pt-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        Env { home, daemon: None }
    }

    fn sock(&self) -> PathBuf {
        self.home.join("Library/Application Support/Prism/prismd.sock")
    }

    /// Starts a helper; `out` receives the pids it reports (children it started).
    fn helper(&self, role: &str) -> (Child, Vec<i32>) {
        let out = self.home.join(format!("helper-{role}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let child = helper_cmd(role, &out).spawn().unwrap();
        let t = Instant::now();
        let reports = matches!(role, "tree" | "orphan");
        while reports && t.elapsed() < Duration::from_secs(10) {
            if let Ok(s) = std::fs::read_to_string(&out)
                && s.ends_with('\n')
            {
                return (child, s.split_whitespace().filter_map(|p| p.parse().ok()).collect());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!reports, "helper {role} never reported");
        (child, Vec::new())
    }

    fn spawn_daemon(&self, extra: &[&str]) -> Child {
        Command::new(PRISM)
            .arg("daemon")
            .args(extra)
            .env("HOME", &self.home)
            .env_remove("DOCKER_HOST")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    fn start(&mut self, extra: &[&str]) {
        let child = self.spawn_daemon(extra);
        self.daemon = Some(child);
        self.wait_ready();
    }

    fn wait_ready(&self) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            if UnixStream::connect(self.sock()).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("daemon did not start");
    }

    fn req(&self, method: &str, params: Value) -> Value {
        let mut s = UnixStream::connect(self.sock()).expect("daemon socket");
        s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        let mut line = serde_json::to_vec(&json!({ "id": 1, "method": method, "params": params })).unwrap();
        line.push(b'\n');
        s.write_all(&line).unwrap();
        let mut out = String::new();
        BufReader::new(s).read_line(&mut out).unwrap();
        serde_json::from_str(&out).unwrap()
    }

    /// Waits until the daemon's snapshot satisfies `f` (it samples every 2 s while "visible").
    fn snapshot_until(&self, what: &str, f: impl Fn(&Value) -> bool) -> Value {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) {
            self.req("visible", Value::Null);
            let s = self.req("snapshot", Value::Null)["result"].clone();
            if f(&s) {
                return s;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        panic!("snapshot never showed {what}");
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        if let Some(mut d) = self.daemon.take() {
            let _ = d.kill();
            let _ = d.wait();
        }
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn alive(pid: i32) -> bool {
    // A zombie still answers kill(0); ask for its state too.
    if unsafe { libc::kill(pid, 0) } != 0 {
        return false;
    }
    let out = Command::new("/bin/ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
    let st = String::from_utf8_lossy(&out.stdout);
    !st.trim().is_empty() && !st.trim().starts_with('Z')
}

fn wait_gone(pid: i32, within: Duration) -> bool {
    let t = Instant::now();
    while t.elapsed() < within {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn wait_exit(child: &mut Child, within: Duration) -> bool {
    let t = Instant::now();
    while t.elapsed() < within {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn in_snapshot(s: &Value, pid: i32) -> bool {
    s["groups"].as_array().is_some_and(|gs| gs.iter().any(|g| g["procs"].as_array().is_some_and(|ps| ps.iter().any(|p| p["pid"] == pid))))
}

// ---- helper processes -------------------------------------------------------------

fn helper_cmd(role: &str, out: &Path) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "helper", "--nocapture", "--test-threads=1", "-q"])
        .env("PRISM_HELPER", role)
        .env("PRISM_HELPER_OUT", out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

/// Not a test: the body of the helper processes above. Without PRISM_HELPER it does nothing.
#[test]
fn helper() {
    let Ok(role) = std::env::var("PRISM_HELPER") else { return };
    let out = PathBuf::from(std::env::var("PRISM_HELPER_OUT").unwrap());
    let report = |pids: &[u32]| {
        let s: Vec<String> = pids.iter().map(u32::to_string).collect();
        std::fs::write(&out, format!("{}\n", s.join(" "))).unwrap();
    };
    let kid = |n: usize| helper_cmd("sleep", &out.with_extension(format!("k{n}"))).spawn().unwrap().id();
    match role.as_str() {
        "sleep" => {}
        "stubborn" => unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_IGN);
        },
        "tree" => report(&[kid(1), kid(2)]),
        // Starts a child and quits right away, like a command that ends but leaves a server running.
        "orphan" => {
            report(&[kid(1)]);
            std::process::exit(0);
        }
        other => panic!("unknown helper role {other}"),
    }
    std::thread::sleep(Duration::from_secs(60));
    std::process::exit(0);
}

// ---- the daemon never outlives what it serves ----------------------------------

#[test]
fn daemon_exits_when_the_app_that_started_it_exits() {
    let mut env = Env::new("parent");
    // Stands in for the app: the daemon is told to live only as long as it does.
    let (mut app, _) = env.helper("sleep");
    env.start(&["--parent", &app.id().to_string()]);

    // Force-quit the "app": no exit handler of its own runs.
    app.kill().unwrap();
    app.wait().unwrap();

    let mut d = env.daemon.take().unwrap();
    assert!(wait_exit(&mut d, Duration::from_secs(3)), "daemon kept running after its app was gone");
    assert!(!env.sock().exists(), "daemon left its socket behind");
}

#[test]
fn daemon_refuses_a_parent_that_is_already_gone() {
    let env = Env::new("deadparent");
    let (mut gone, _) = env.helper("sleep");
    let pid = gone.id();
    gone.kill().unwrap();
    gone.wait().unwrap();
    let mut d = env.spawn_daemon(&["--parent", &pid.to_string()]);
    assert!(wait_exit(&mut d, Duration::from_secs(3)), "daemon started for a parent that no longer exists");
    assert!(!env.sock().exists());
}

#[test]
fn daemon_stops_cleanly_on_sigterm_and_sigint() {
    for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        let mut env = Env::new(&format!("sig{sig}"));
        env.start(&[]);
        let mut d = env.daemon.take().unwrap();
        unsafe { libc::kill(d.id() as i32, sig) };
        assert!(wait_exit(&mut d, Duration::from_secs(3)), "daemon ignored signal {sig}");
        assert!(d.wait().unwrap().success(), "daemon should exit 0 on signal {sig}");
        assert!(!env.sock().exists(), "socket left behind after signal {sig}");
    }
}

#[test]
fn a_second_daemon_refuses_to_start_and_the_first_keeps_working() {
    let mut env = Env::new("twice");
    env.start(&[]);
    let out = Command::new(PRISM).arg("daemon").env("HOME", &env.home).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already running"));
    assert_eq!(env.req("ping", Value::Null)["result"]["ok"], true);
}

#[test]
fn stale_socket_from_a_crash_does_not_block_a_new_daemon() {
    let mut env = Env::new("stale");
    env.start(&[]);
    // SIGKILL cannot be caught: this is a crash that leaves the socket file.
    let mut d = env.daemon.take().unwrap();
    d.kill().unwrap();
    d.wait().unwrap();
    assert!(env.sock().exists());
    env.start(&[]);
    assert_eq!(env.req("ping", Value::Null)["result"]["ok"], true);
}

// ---- stopping processes leaves nothing behind -----------------------------------

#[test]
fn stop_previews_first_then_stops_the_process_and_everything_it_started() {
    let mut env = Env::new("tree");
    env.start(&[]);
    let (mut shell, workers) = env.helper("tree");
    let pid = shell.id() as i32;
    let workers: Vec<i32> = workers;
    assert_eq!(workers.len(), 2);
    assert!(workers.iter().all(|&w| alive(w)));
    env.snapshot_until("the test shell", |s| in_snapshot(s, pid));

    // Without confirm: only a preview, nothing is touched.
    let preview = env.req("act", json!({ "action": "kill", "pid": pid }));
    let label = preview["result"]["preview"][0]["label"].as_str().unwrap().to_string();
    assert!(label.contains("2 processes it started"), "preview should mention the children: {label}");
    assert!(alive(pid) && workers.iter().all(|&w| alive(w)));

    let done = env.req("act", json!({ "action": "kill", "pid": pid, "confirm": true }));
    assert_eq!(done["result"]["results"][0]["ok"], true, "{done}");
    let _ = shell.wait();
    for w in workers {
        assert!(wait_gone(w, Duration::from_secs(5)), "child {w} was left running");
    }
}

#[test]
fn stop_escalates_when_a_process_ignores_the_polite_request() {
    let mut env = Env::new("stubborn");
    env.start(&[]);
    // Ignored signals stay ignored across exec: this worker cannot be stopped with SIGTERM.
    let (mut shell, _) = env.helper("stubborn");
    let pid = shell.id() as i32;
    std::thread::sleep(Duration::from_millis(300)); // let it install SIG_IGN
    env.snapshot_until("the stubborn worker", |s| in_snapshot(s, pid));
    let t = Instant::now();
    let done = env.req("act", json!({ "action": "kill", "pid": pid, "confirm": true }));
    assert_eq!(done["result"]["results"][0]["ok"], true, "{done}");
    let _ = shell.wait();
    assert!(t.elapsed() >= Duration::from_secs(3), "SIGKILL should only follow a 3 s grace period");
    assert!(!alive(pid));
}

#[test]
fn a_process_left_behind_by_a_finished_command_is_reported_as_orphan() {
    let mut env = Env::new("orphan");
    env.start(&[]);
    // The command starts a worker and ends right away; the worker keeps running.
    let (mut cmd, left) = env.helper("orphan");
    assert!(cmd.wait().unwrap().success());
    let pid = left[0];
    assert!(alive(pid), "worker should have kept running");
    let s = env.snapshot_until("the worker as orphan", |s| {
        s["groups"].as_array().is_some_and(|gs| gs.iter().any(|g| g["procs"].as_array().is_some_and(|ps| ps.iter().any(|p| p["pid"] == pid && p["orphan"] == true))))
    });
    assert!(s["findings"].as_array().unwrap().iter().any(|f| f["id"].as_str().unwrap_or("").starts_with("orphans")), "no orphan finding");

    // The cleanup preview lists it (preview only: never touch the user's other orphans).
    let preview = env.req("act", json!({ "action": "orphans" }));
    assert!(preview["result"]["preview"].as_array().unwrap().iter().any(|i| i["id"] == pid.to_string()));

    let done = env.req("act", json!({ "action": "kill", "pid": pid, "confirm": true }));
    assert_eq!(done["result"]["results"][0]["ok"], true);
    assert!(wait_gone(pid, Duration::from_secs(5)));
}

#[test]
fn macos_processes_and_unknown_pids_are_refused() {
    let mut env = Env::new("refuse");
    env.start(&[]);
    for pid in [1, 0, -1, 999_999] {
        let r = env.req("act", json!({ "action": "kill", "pid": pid, "confirm": true }));
        assert!(r["error"].is_string(), "pid {pid} should be refused: {r}");
    }
    let r = env.req("act", json!({ "action": "trash", "path": "/etc/hosts", "confirm": true }));
    assert!(r["error"].as_str().unwrap_or("").contains("home"), "{r}");
    assert!(Path::new("/etc/hosts").exists());
}

#[test]
fn trash_moves_into_the_trash_and_never_deletes() {
    let mut env = Env::new("trash");
    std::fs::create_dir_all(env.home.join(".Trash")).unwrap();
    let f = env.home.join("big-cache.bin");
    std::fs::write(&f, b"x").unwrap();
    env.start(&[]);
    let preview = env.req("act", json!({ "action": "trash", "path": f }));
    assert!(preview["result"]["confirm_required"] == true && f.exists());
    let done = env.req("act", json!({ "action": "trash", "path": f, "confirm": true }));
    assert_eq!(done["result"]["results"][0]["ok"], true, "{done}");
    assert!(!f.exists() && env.home.join(".Trash/big-cache.bin").exists());
    let log = std::fs::read_to_string(env.home.join("Library/Application Support/Prism/actions.log")).unwrap();
    assert!(log.contains("\"trash\""), "every action is written to the audit log");
}

// ---- ports ------------------------------------------------------------------------

#[test]
fn listening_ports_show_their_owner_and_reach() {
    let local = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let open = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let (lp, op) = (local.local_addr().unwrap().port(), open.local_addr().unwrap().port());
    let me = std::process::id() as i32;

    let mut env = Env::new("ports");
    env.start(&[]);
    let s = env.snapshot_until("our two ports", |s| {
        s["ports"].as_array().is_some_and(|ps| [lp, op].iter().all(|p| ps.iter().any(|r| r["port"] == *p)))
    });
    let row = |p: u16| s["ports"].as_array().unwrap().iter().find(|r| r["port"] == p).unwrap().clone();
    let (l, o) = (row(lp), row(op));
    assert_eq!(l["pid"], me);
    assert_eq!(l["public"], false, "127.0.0.1 is local only");
    assert_eq!(o["public"], true, "0.0.0.0 is reachable from the network");
    assert!(l["mem"].as_u64().unwrap() > 0);
    assert!(!l["label"].as_str().unwrap().is_empty());
}

// ---- the CLI works without a daemon -------------------------------------------------

#[test]
fn cli_one_shot_works_without_a_daemon_and_leaves_nothing_running() {
    let env = Env::new("cli");
    let out = Command::new(PRISM).arg("json").env("HOME", &env.home).output().unwrap();
    assert!(out.status.success());
    let s: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(s["process_count"].as_u64().unwrap() > 10);
    assert!(s["cpu"]["cores"].as_u64().unwrap() >= 1);
    assert!(!env.sock().exists(), "a one-shot must not leave a daemon or socket");
}
