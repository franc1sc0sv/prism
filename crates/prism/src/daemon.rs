//! `prism daemon`: samples on an adaptive cadence, records history and answers
//! requests on a unix socket (one JSON object per line, both ways).
//!
//! Cadence: every 2 s while a client says it is visible or the Mac is busy (a quarter of
//! its cores or more), every 5 s otherwise.
//! A sample costs a few milliseconds, so the background cost stays near zero.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use prism_core::classify::RulePack;
use prism_core::snapshot::{Collector, Snapshot, now};
use serde_json::{Value, json};

use crate::recordings::Recordings;
use crate::store::{Point, Store};
use prism_core::sessions::{Kind, Session, assess};

pub use prism_core::client::{data_dir, request, socket_path};

/// Built-in rules, then the user's own (`rules.toml`) and learned ones (`learned.toml`) on top.
pub fn load_rules() -> RulePack {
    let mut rules = RulePack::builtin();
    for name in ["learned.toml", "rules.toml"] {
        if let Ok(text) = std::fs::read_to_string(data_dir().join(name)) {
            match RulePack::parse(&text) {
                Ok(extra) => rules.prepend(extra),
                Err(e) => eprintln!("prism: ignoring {name}: {e}"),
            }
        }
    }
    rules
}

struct Shared {
    latest: RwLock<Snapshot>,
    store: Mutex<Store>,
    recordings: Mutex<Recordings>,
    /// Sessions running right now (with their timelines).
    live: RwLock<Vec<Session>>,
    /// Unix time until which a client wants fast updates.
    active_until: AtomicU64,
    started: Instant,
}

/// `parent`: exit as soon as this process is gone (an app that started us as its child).
pub fn run(parent: Option<i32>) -> anyhow::Result<()> {
    // Block stop signals before any thread starts, so only the watcher thread gets them.
    let signals = block_stop_signals();
    let dir = data_dir();
    std::fs::create_dir_all(&dir)?;
    let sock = socket_path();
    if UnixStream::connect(&sock).is_ok() {
        anyhow::bail!("another prism daemon is already running ({})", sock.display());
    }
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock)?;
    watch_for_exit(signals, sock.clone(), parent)?;

    let recordings = Recordings::open(&dir)?;
    let mut collector = Collector::new(load_rules());
    collector.recorder.restore(recordings.load_open());
    collector.start_docker(Duration::from_secs(15));
    collector.collect(); // prime CPU deltas

    let shared = Arc::new(Shared {
        latest: RwLock::new(Snapshot::default()),
        store: Mutex::new(Store::open(&dir)?),
        recordings: Mutex::new(recordings),
        live: RwLock::new(Vec::new()),
        active_until: AtomicU64::new(0),
        started: Instant::now(),
    });

    {
        let shared = shared.clone();
        std::thread::Builder::new().name("api".into()).spawn(move || {
            for conn in listener.incoming().flatten() {
                let shared = shared.clone();
                std::thread::spawn(move || serve(conn, &shared));
            }
        })?;
    }

    eprintln!("prism daemon: listening on {}", sock.display());
    let mut last_widget = 0;
    // Tests run the daemon faster; normal use never sets this.
    let fixed_tick = std::env::var("PRISM_TICK_MS").ok().and_then(|v| v.parse().ok()).map(Duration::from_millis);
    let mut ticks: u64 = 0;
    let mut busy = false;
    loop {
        // Fast while a window is open, or while the Mac is busy (so short, heavy commands
        // get a real timeline); slow when idle, where a sample would only cost.
        let active = busy || shared.active_until.load(Ordering::Relaxed) > now();
        let tick = fixed_tick.unwrap_or(if active { Duration::from_secs(2) } else { Duration::from_secs(5) });
        std::thread::sleep(tick);

        let snap = collector.collect();
        ticks += 1;
        busy = snap.cpu.busy >= snap.cpu.cores as f64 * 0.25;
        {
            let closed = collector.recorder.take_closed();
            let mut rec = shared.recordings.lock().unwrap();
            for s in closed {
                if let Err(e) = rec.add(s) {
                    eprintln!("prism: session write failed: {e}");
                }
            }
            // Save what is still running about every 30 s, so a restart can continue it.
            if ticks % 15 == 0 {
                rec.save_open(&collector.recorder.checkpoint());
            }
        }
        *shared.live.write().unwrap() = collector.recorder.live().cloned().collect();
        let point = Point::from_snapshot(&snap);
        if let Err(e) = shared.store.lock().unwrap().record(point) {
            eprintln!("prism: history write failed: {e}");
        }
        // Widgets and the menu bar can read this without talking to the socket.
        if snap.ts >= last_widget + 30 {
            write_widget_file(&snap);
            last_widget = snap.ts;
        }
        *shared.latest.write().unwrap() = snap;
    }
}

// ---- leaving no trace ---------------------------------------------------------
// The daemon never outlives what it serves: it stops on SIGTERM/SIGINT/SIGHUP and,
// when started by an app, the moment that app exits (even if the app was killed).
// Either way it removes its socket first, so nothing stale is left behind.

fn block_stop_signals() -> libc::sigset_t {
    // SAFETY: plain sigset manipulation on a local value.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut set, s);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    }
}

fn watch_for_exit(signals: libc::sigset_t, sock: PathBuf, parent: Option<i32>) -> anyhow::Result<()> {
    {
        let sock = sock.clone();
        std::thread::Builder::new().name("signals".into()).spawn(move || {
            let mut sig = 0;
            // SAFETY: waits on the signals blocked in block_stop_signals.
            unsafe { libc::sigwait(&signals, &mut sig) };
            shutdown(&sock, &format!("signal {sig}"));
        })?;
    }
    if let Some(pid) = parent {
        // SAFETY: kqueue/kevent with a stack-allocated event.
        let kq = unsafe { libc::kqueue() };
        anyhow::ensure!(kq >= 0, "kqueue failed");
        let mut ev: libc::kevent = unsafe { std::mem::zeroed() };
        ev.ident = pid as usize;
        ev.filter = libc::EVFILT_PROC;
        ev.flags = libc::EV_ADD | libc::EV_ONESHOT;
        ev.fflags = libc::NOTE_EXIT;
        let r = unsafe { libc::kevent(kq, &ev, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
        if r < 0 {
            // Already gone before we could watch it.
            shutdown(&sock, &format!("parent {pid} is not running"));
        }
        std::thread::Builder::new().name("parent".into()).spawn(move || {
            let mut out: libc::kevent = unsafe { std::mem::zeroed() };
            unsafe { libc::kevent(kq, std::ptr::null(), 0, &mut out, 1, std::ptr::null()) };
            shutdown(&sock, &format!("parent {pid} exited"));
        })?;
    }
    Ok(())
}

fn shutdown(sock: &std::path::Path, why: &str) -> ! {
    let _ = std::fs::remove_file(sock);
    eprintln!("prism daemon: stopping ({why})");
    std::process::exit(0);
}

fn serve(conn: UnixStream, shared: &Shared) {
    let Ok(read) = conn.try_clone() else { return };
    let mut out = conn;
    for line in BufReader::new(read).lines().map_while(Result::ok) {
        let req: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);
        let reply = match handle(method, &params, shared) {
            Ok(result) => json!({ "id": id, "result": result }),
            Err(e) => json!({ "id": id, "error": e.to_string() }),
        };
        let mut bytes = serde_json::to_vec(&reply).unwrap_or_default();
        bytes.push(b'\n');
        if out.write_all(&bytes).is_err() {
            return;
        }
    }
}

fn handle(method: &str, params: &Value, shared: &Shared) -> anyhow::Result<Value> {
    match method {
        "ping" => Ok(json!({ "ok": true, "uptime": shared.started.elapsed().as_secs() })),
        // A visible window or popover calls this; it keeps the fast cadence for 10 s.
        "visible" => {
            shared.active_until.store(now() + 10, Ordering::Relaxed);
            Ok(json!(true))
        }
        "snapshot" => Ok(serde_json::to_value(&*shared.latest.read().unwrap())?),
        "history" => {
            let until = params.get("until").and_then(Value::as_u64).unwrap_or_else(now);
            let since = params.get("since").and_then(Value::as_u64).unwrap_or(until.saturating_sub(3600));
            Ok(serde_json::to_value(shared.store.lock().unwrap().query(since, until))?)
        }
        // Where resources went over a window (see report.rs).
        "report" => report(params, shared),
        "stats" => Ok(json!({
            "history_bytes": shared.store.lock().unwrap().size_bytes(),
            "sessions_bytes": shared.recordings.lock().unwrap().size_bytes(),
            "uptime": shared.started.elapsed().as_secs(),
            "own": shared.latest.read().unwrap().own,
        })),
        "act" => crate::actions::handle(params, &shared.latest.read().unwrap()),
        "sessions" => sessions(params, shared),
        "session" => {
            let id = params.get("id").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("session needs an id"))?;
            session(id, shared)
        }
        other => anyhow::bail!("unknown method '{other}'"),
    }
}

/// Running sessions worth showing, judged so far.
fn live_sessions(shared: &Shared, rec: &Recordings) -> Vec<Session> {
    shared
        .live
        .read()
        .unwrap()
        .iter()
        // Agents always; commands once they do real work; apps once they are big.
        .filter(|s| s.kind == Kind::Agent || s.worth_keeping() || (s.kind == Kind::Command && s.peak_cores >= 0.5))
        .map(|s| {
            let mut s = s.summary();
            s.flags = assess(&s, rec.usual(&s).as_ref());
            s
        })
        .collect()
}

/// `report {since?, until?}`: usage per group and container from the history, costs per
/// kind of work from the sessions (running and finished), and hints.
fn report(params: &Value, shared: &Shared) -> anyhow::Result<Value> {
    let until = params.get("until").and_then(Value::as_u64).unwrap_or_else(now);
    let since = params.get("since").and_then(Value::as_u64).unwrap_or(until.saturating_sub(86400));
    let cores = shared.latest.read().unwrap().machine.cores;
    let points = shared.store.lock().unwrap().query(since, until);
    let usage = crate::report::usage(&points, since, until, cores);
    let rec = shared.recordings.lock().unwrap();
    let sessions: Vec<Session> = live_sessions(shared, &rec).into_iter().chain(rec.list(since, until, None)).collect();
    let costs = crate::report::costs(&sessions);
    let hints = crate::report::hints(&usage, &costs);
    Ok(json!({ "usage": usage, "costs": costs, "hints": hints }))
}

/// `sessions {since?, until?, kind?, flagged?, limit?}`: running sessions, then finished
/// ones that overlap the window (newest first).
fn sessions(params: &Value, shared: &Shared) -> anyhow::Result<Value> {
    let until = params.get("until").and_then(Value::as_u64).unwrap_or_else(now);
    let since = params.get("since").and_then(Value::as_u64).unwrap_or(until.saturating_sub(86400));
    let kind: Option<Kind> = params.get("kind").and_then(|k| serde_json::from_value(k.clone()).ok());
    let flagged = params.get("flagged").and_then(Value::as_bool).unwrap_or(false);
    let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(400) as usize;
    let rec = shared.recordings.lock().unwrap();
    let mut live = live_sessions(shared, &rec);
    live.retain(|s| kind.is_none_or(|k| s.kind == k));
    live.sort_by(|a, b| b.cpu_s.total_cmp(&a.cpu_s));
    let mut all: Vec<Session> = live.into_iter().chain(rec.list(since, until, kind)).collect();
    if flagged {
        all.retain(|s| !s.flags.is_empty());
    }
    all.truncate(limit);
    Ok(serde_json::to_value(all)?)
}

/// `session {id}`: one session with its timeline, what is usual for it, and the
/// commands it ran (for agent sessions).
fn session(id: &str, shared: &Shared) -> anyhow::Result<Value> {
    let rec = shared.recordings.lock().unwrap();
    let mut s = match shared.live.read().unwrap().iter().find(|s| s.id == id).cloned() {
        Some(s) => s,
        None => rec.get(id).ok_or_else(|| anyhow::anyhow!("no session '{id}'"))?,
    };
    let usual = rec.usual(&s);
    if s.running() {
        s.flags = assess(&s, usual.as_ref());
    }
    let mut children: Vec<Session> = live_sessions(shared, &rec).into_iter().filter(|c| c.parent.as_deref() == Some(id)).collect();
    children.extend(rec.children(id));
    children.sort_by_key(|c| c.start);
    Ok(json!({ "session": s, "usual": usual, "children": children }))
}

fn write_widget_file(s: &Snapshot) {
    let compact = json!({
        "ts": s.ts,
        "cpu": { "busy": s.cpu.busy, "cores": s.cpu.cores },
        "mem": { "used": s.memory.used, "total": s.memory.total, "swap": s.memory.swap_used, "pressure": s.memory.pressure },
        "disk": { "used": s.disk.used, "total": s.disk.total, "free": s.disk.free },
        "top": s.groups.iter().take(5).map(|g| json!({ "label": g.label, "cores": g.cores, "mem": g.mem })).collect::<Vec<_>>(),
        "findings": s.findings.iter().take(3).map(|f| json!({ "value": f.value, "text": f.text, "level": f.level })).collect::<Vec<_>>(),
    });
    let path = data_dir().join("widget.json");
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, compact.to_string()).is_ok() {
        let _ = std::fs::rename(tmp, path);
    }
}

const LAUNCH_AGENT: &str = "dev.prism.daemon";

/// Installs a per-user LaunchAgent so the daemon starts at login and restarts if it exits.
pub fn install() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let home = std::env::var("HOME")?;
    let plist = PathBuf::from(&home).join(format!("Library/LaunchAgents/{LAUNCH_AGENT}.plist"));
    let log = data_dir().join("daemon.log");
    std::fs::create_dir_all(data_dir())?;
    std::fs::write(
        &plist,
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LAUNCH_AGENT}</string>
  <key>ProgramArguments</key><array><string>{}</string><string>daemon</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ProcessType</key><string>Adaptive</string>
  <key>Nice</key><integer>5</integer>
  <key>LowPriorityIO</key><true/>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
            exe.display(),
            log.display()
        ),
    )?;
    let uid = unsafe { libc::getuid() };
    let _ = std::process::Command::new("launchctl").args(["bootout", &format!("gui/{uid}/{LAUNCH_AGENT}")]).output();
    let st = std::process::Command::new("launchctl").args(["bootstrap", &format!("gui/{uid}"), &plist.display().to_string()]).status()?;
    anyhow::ensure!(st.success(), "launchctl bootstrap failed");
    println!("Prism daemon installed and started ({}).", plist.display());
    Ok(())
}

pub fn uninstall() -> anyhow::Result<()> {
    let home = std::env::var("HOME")?;
    let plist = PathBuf::from(&home).join(format!("Library/LaunchAgents/{LAUNCH_AGENT}.plist"));
    let uid = unsafe { libc::getuid() };
    let _ = std::process::Command::new("launchctl").args(["bootout", &format!("gui/{uid}/{LAUNCH_AGENT}")]).output();
    let _ = std::fs::remove_file(&plist);
    let _ = std::fs::remove_file(socket_path());
    println!("Prism daemon removed. History is kept in {}.", data_dir().display());
    Ok(())
}
