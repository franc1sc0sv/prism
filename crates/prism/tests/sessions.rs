//! Session recordings, end to end: a real daemon watching real, heavy processes.
//!
//! The work is this test binary re-run in a helper role:
//! - `burn`: keeps N threads busy for S seconds (PRISM_BURN_THREADS, PRISM_BURN_SECS).
//! - `agent`: a copy of this binary named `claude`, so Prism sees an AI agent session;
//!   it runs a `burn` command through a shell, like an agent's shell tool does.
//!
//! Commands are started through a detached `/bin/sh -c`, like a terminal tab would. These tests
//! saturate every core on purpose, so they run one at a time.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const PRISM: &str = env!("CARGO_BIN_EXE_prism");
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Env {
    home: PathBuf,
    daemon: Option<Child>,
    kids: Vec<Child>,
    /// Helpers that are grandchildren (behind a shell); killed on drop so a failing
    /// test never leaves a busy process behind.
    pids: Vec<i32>,
}

impl Env {
    fn new(tag: &str) -> Self {
        let home = PathBuf::from(format!("/tmp/ps-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let mut e = Env { home, daemon: None, kids: Vec::new(), pids: Vec::new() };
        e.start_daemon();
        e
    }

    fn sock(&self) -> PathBuf {
        self.home.join("Library/Application Support/Prism/prismd.sock")
    }

    fn start_daemon(&mut self) {
        let child = Command::new(PRISM)
            .arg("daemon")
            .env("HOME", &self.home)
            .env("PRISM_TICK_MS", "500")
            .env_remove("DOCKER_HOST")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.daemon = Some(child);
        let t = Instant::now();
        while UnixStream::connect(self.sock()).is_err() {
            assert!(t.elapsed() < Duration::from_secs(10), "daemon did not start");
            std::thread::sleep(Duration::from_millis(50));
        }
        // Let it take its first samples (CPU rates need two).
        std::thread::sleep(Duration::from_millis(1200));
    }

    /// Kills the daemon the hard way, like a crash: no clean shutdown, no final save.
    fn crash_daemon(&mut self) {
        if let Some(mut d) = self.daemon.take() {
            d.kill().unwrap();
            d.wait().unwrap();
        }
    }

    fn req(&self, method: &str, params: Value) -> Value {
        let mut s = UnixStream::connect(self.sock()).expect("daemon socket");
        s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        let mut line = serde_json::to_vec(&json!({ "id": 1, "method": method, "params": params })).unwrap();
        line.push(b'\n');
        s.write_all(&line).unwrap();
        let mut out = String::new();
        BufReader::new(s).read_line(&mut out).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(v.get("error").is_none(), "{method} failed: {v}");
        v["result"].clone()
    }

    /// Runs `burn` through a shell, like typing it in a terminal. Returns the burner's pid.
    fn command(&mut self, threads: u32, secs: f64, tag: &str) -> i32 {
        let out = self.home.join(format!("pid-{tag}-{}", self.pids.len()));
        let child = Command::new("/bin/sh")
            .arg("-c")
            // Like a terminal tab: a shell that is not inside this `cargo test` (the outer
            // shell exits, so the inner one belongs to launchd) runs the command.
            // `; true` keeps the inner shell as the parent instead of exec-ing the command.
            .arg(format!(
                "/bin/sh -c '\"$0\" --exact helper {tag} --nocapture --test-threads=1 -q; true' \"$0\" >/dev/null 2>&1 &"
            ))
            .arg(test_binary())
            .env("PRISM_HELPER", "burn")
            .env("PRISM_BURN_THREADS", threads.to_string())
            .env("PRISM_BURN_SECS", secs.to_string())
            .env("PRISM_HELPER_OUT", &out)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.kids.push(child);
        let pid = read_pid(&out);
        self.pids.push(pid);
        pid
    }

    /// A finished session for this pid, once the daemon has closed it.
    fn finished(&self, pid: i32) -> Value {
        let t = Instant::now();
        loop {
            let list = self.req("sessions", json!({}));
            if let Some(s) = list.as_array().unwrap().iter().find(|s| s["pid"] == pid && !s["end"].is_null()) {
                return s.clone();
            }
            if t.elapsed() > Duration::from_secs(40) {
                let all = self.req("sessions", json!({ "since": 0 }));
                let mine: Vec<String> = all
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|s| s["kind"] != "app")
                    .map(|s| format!("{} pid={} parent={} end={} cpu={}", s["id"], s["pid"], s["parent"], s["end"], s["cpu_s"]))
                    .collect();
                panic!("no finished session for pid {pid}; sessions: {mine:#?}");
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn wait_kids(&mut self) {
        for k in &mut self.kids {
            let _ = k.wait();
        }
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        for &pid in &self.pids {
            // SAFETY: plain signal to a helper this test started.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        for k in &mut self.kids {
            let _ = k.kill();
            let _ = k.wait();
        }
        self.crash_daemon();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn test_binary() -> PathBuf {
    std::env::var_os("PRISM_TESTBIN").map(PathBuf::from).unwrap_or_else(|| std::env::current_exe().unwrap())
}

fn read_pid(out: &Path) -> i32 {
    let t = Instant::now();
    loop {
        if let Ok(s) = std::fs::read_to_string(out)
            && let Some(pid) = s.lines().next().and_then(|l| l.trim().parse().ok())
        {
            return pid;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "helper never reported its pid");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn cores() -> u32 {
    std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(8)
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

fn flag_ids(s: &Value) -> Vec<String> {
    s["flags"].as_array().unwrap().iter().map(|f| f["id"].as_str().unwrap().to_string()).collect()
}

/// The helper roles. A plain `cargo test` runs this as an ordinary test that does nothing.
#[test]
fn helper() {
    let Ok(role) = std::env::var("PRISM_HELPER") else { return };
    if let Ok(out) = std::env::var("PRISM_HELPER_OUT") {
        std::fs::write(out, format!("{}\n", std::process::id())).unwrap();
    }
    let num = |k: &str, d: f64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    match role.as_str() {
        "burn" => {
            let until = Instant::now() + Duration::from_secs_f64(num("PRISM_BURN_SECS", 3.0));
            let threads: Vec<_> = (0..num("PRISM_BURN_THREADS", 1.0) as u32)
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
            for t in threads {
                t.join().unwrap();
            }
        }
        "agent" => {
            // Lives at least PRISM_AGENT_SECS and runs one command through a shell meanwhile.
            let started = Instant::now();
            let testbin = std::env::var("PRISM_TESTBIN").unwrap();
            let cmd_out = std::env::var("PRISM_AGENT_CMD_OUT").unwrap();
            std::thread::sleep(Duration::from_millis(800));
            Command::new("/bin/sh")
                .arg("-c")
                .arg("\"$0\" --exact helper --nocapture --test-threads=1 -q; true")
                .arg(&testbin)
                .env("PRISM_HELPER", "burn")
                .env("PRISM_BURN_SECS", "3")
                .env("PRISM_BURN_THREADS", "2")
                .env("PRISM_HELPER_OUT", cmd_out)
                .stdout(Stdio::null())
                .status()
                .unwrap();
            let total = Duration::from_secs_f64(num("PRISM_AGENT_SECS", 12.0));
            if let Some(rest) = total.checked_sub(started.elapsed()) {
                std::thread::sleep(rest);
            }
        }
        other => panic!("unknown helper role {other}"),
    }
}

#[test]
fn a_finished_command_is_recorded_with_its_whole_cost() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut env = Env::new("cost");
    let pid = env.command(1, 4.0, "cost");
    let s = env.finished(pid);

    assert_eq!(s["kind"], "command");
    // Named after its program and plain words; the word after a flag (`--exact helper`) is left out.
    let label = s["label"].as_str().unwrap();
    assert!(label.starts_with("sessions-") && label.ends_with(" cost"), "named after its command line: {label}");
    assert!(!label.contains("helper"), "flag values stay out of labels: {label}");
    assert!((2.5..=5.0).contains(&f(&s["cpu_s"])), "one busy thread for 4 s is about 4 core-seconds: {s}");
    assert!((0.6..=1.4).contains(&f(&s["peak_cores"])), "about one core at its peak: {s}");
    assert!((3.0..=7.0).contains(&(f(&s["end"]) - f(&s["start"]))), "lasted about 4 s: {s}");

    let full = env.req("session", json!({ "id": s["id"] }));
    let series = full["session"]["series"].as_array().unwrap();
    assert!(series.len() >= 4, "a timeline with a point per tick: {}", series.len());
    assert!(series.iter().all(|p| f(&p["b"]) > 0.0), "every point knows how busy the whole Mac was");
}

#[test]
fn work_saturating_the_mac_slows_a_session_and_is_named_as_the_cause() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut env = Env::new("busy");
    // A heavy job on every core, then a small one that has to share with it.
    let hog = env.command(cores() + 2, 16.0, "hog");
    std::thread::sleep(Duration::from_millis(1500));
    let victim = env.command(1, 12.0, "victim");
    let s = env.finished(victim);

    let share = f(&s["busy_s"]) / f(&s["observed"]);
    assert!(share >= 0.6, "the Mac was saturated for most of the run: {s}");
    assert!(flag_ids(&s).contains(&"slowed".to_string()), "flagged as slowed: {s}");
    let top = &s["others"][0];
    assert!(top["label"].as_str().unwrap().contains("hog"), "the hog is named as the biggest competitor: {s}");
    assert!(f(&top["cpu_s"]) >= f(&s["busy_s"]) * (cores() as f64) * 0.6, "and it used most of the cores meanwhile: {s}");
    let text = s["flags"].as_array().unwrap().iter().find(|x| x["id"] == "slowed").unwrap()["text"].as_str().unwrap().to_string();
    assert!(text.contains("hog"), "the explanation names it too: {text}");

    let h = env.finished(hog);
    assert!(f(&h["peak_cores"]) >= cores() as f64 * 0.7, "the hog used most cores: {h}");
    assert!(flag_ids(&h).contains(&"cause".to_string()), "the hog is called the cause of the busy Mac: {h}");
    assert!(!flag_ids(&h).contains(&"slowed".to_string()), "not a victim of it: {h}");
}

#[test]
fn an_agent_session_records_the_commands_it_ran() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut env = Env::new("agent");
    let bin = env.home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::copy(test_binary(), &claude).unwrap();
    let out = env.home.join("pid-agent");
    let cmd_out = env.home.join("pid-agent-cmd");
    let child = Command::new(&claude)
        .args(["--exact", "helper", "--nocapture", "--test-threads=1", "-q"])
        .env("PRISM_HELPER", "agent")
        .env("PRISM_TESTBIN", test_binary())
        .env("PRISM_HELPER_OUT", &out)
        .env("PRISM_AGENT_CMD_OUT", &cmd_out)
        .env("PRISM_AGENT_SECS", "12")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    env.kids.push(child);
    let agent_pid = read_pid(&out);
    env.pids.push(agent_pid);
    let cmd_pid = read_pid(&cmd_out);
    env.pids.push(cmd_pid);

    // While it runs, it is listed as a live agent session.
    let t = Instant::now();
    loop {
        let list = env.req("sessions", json!({ "kind": "agent" }));
        if list.as_array().unwrap().iter().any(|s| s["pid"] == agent_pid && s["end"].is_null()) {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(15), "agent never showed up as running");
        std::thread::sleep(Duration::from_millis(300));
    }

    let a = env.finished(agent_pid);
    assert_eq!(a["kind"], "agent");
    assert_eq!(a["label"], "Claude Code");
    let c = env.finished(cmd_pid);
    assert_eq!(c["parent"], a["id"], "the command belongs to the agent session");
    assert!(f(&c["cpu_s"]) >= 3.0, "two threads for 3 s: {c}");
    assert!(f(&a["cpu_s"]) >= f(&c["cpu_s"]) * 0.9, "the agent's total includes its command: {a} vs {c}");

    let detail = env.req("session", json!({ "id": a["id"] }));
    let kids = detail["children"].as_array().unwrap();
    assert!(kids.iter().any(|k| k["pid"] == cmd_pid), "the agent's detail lists the command: {detail}");
}

#[test]
fn a_run_much_heavier_than_its_usual_runs_stands_out() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut env = Env::new("usual");
    for i in 0..3 {
        let pid = env.command(1, 3.0, "job");
        let s = env.finished(pid);
        assert!(!flag_ids(&s).contains(&"heavier".to_string()), "run {i} is normal: {s}");
    }
    let pid = env.command(4, 3.0, "job");
    let s = env.finished(pid);
    assert!(flag_ids(&s).contains(&"heavier".to_string()), "four times the usual CPU stands out: {s}");
    let detail = env.req("session", json!({ "id": s["id"] }));
    assert_eq!(detail["usual"]["runs"], 3);
    assert!((2.0..=4.5).contains(&f(&detail["usual"]["cpu_s"])), "usual is about 3 core-seconds: {detail}");
}

#[test]
fn a_daemon_crash_loses_neither_finished_nor_running_sessions() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut env = Env::new("crash");
    let done = env.command(1, 3.0, "before");
    let first = env.finished(done);
    let long = env.command(1, 20.0, "long");
    // Long enough for a checkpoint (every 15 ticks of 0.5 s).
    std::thread::sleep(Duration::from_secs(9));
    let crashed_at = prism_core_now();
    env.crash_daemon();
    std::thread::sleep(Duration::from_secs(1));
    env.start_daemon();

    let s = env.finished(long);
    let full = env.req("session", json!({ "id": s["id"] }));
    let series = full["session"]["series"].as_array().unwrap();
    assert!(series.iter().any(|p| f(&p["t"]) < crashed_at as f64 - 3.0), "points from before the crash are kept");
    assert!(series.iter().any(|p| f(&p["t"]) > crashed_at as f64 + 2.0), "and recording continued after it");
    assert!(f(&s["cpu_s"]) >= 12.0, "most of its 20 core-seconds were seen: {s}");

    let list = env.req("sessions", json!({}));
    assert!(list.as_array().unwrap().iter().any(|x| x["id"] == first["id"]), "the earlier session is still there");
    env.wait_kids();
}

fn prism_core_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}
