//! The real app binary, end to end: it starts its background service, and never
//! leaves it behind, however the app ends.
//!
//! Run with the daemon built next to the app:
//!   cargo build --profile fast -p prism
//!   cargo test --profile fast -p prism-app --features custom-protocol
//! A Prism window opens briefly while these run (each in a throwaway HOME).

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const APP: &str = env!("CARGO_BIN_EXE_prism-app");
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Self {
        let p = PathBuf::from(format!("/tmp/pa-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Home(p)
    }
    fn sock(&self) -> PathBuf {
        self.0.join("Library/Application Support/Prism/prismd.sock")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait(what: &str, secs: u64, ok: impl Fn() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(secs), "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Pids of daemons started with `--parent <app>`.
fn daemons_of(app: u32) -> Vec<u32> {
    let out = Command::new("/usr/bin/pgrep").args(["-f", &format!("prism daemon --parent {app}$")]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).split_whitespace().filter_map(|p| p.parse().ok()).collect()
}

fn alive(pid: u32) -> bool {
    Command::new("/bin/kill").args(["-0", &pid.to_string()]).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

fn launch(home: &Home) -> (std::process::Child, u32) {
    let daemon = PathBuf::from(APP).with_file_name("prism");
    assert!(daemon.exists(), "build the daemon next to the app first: cargo build --profile fast -p prism");
    let app = Command::new(APP).env("HOME", &home.0).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let pid = app.id();
    wait("the app never started its background service", 20, || home.sock().exists());
    let d = daemons_of(pid);
    assert_eq!(d.len(), 1, "exactly one daemon, started as the app's child: {d:?}");
    (app, d[0])
}

fn ends_with_app(how: &str) {
    let _one = ONE_WINDOW_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let home = Home::new(how);
    let (mut app, daemon) = launch(&home);
    Command::new("/bin/kill").args([how, &app.id().to_string()]).status().unwrap();
    let _ = app.wait();
    wait("the daemon outlived the app", 5, || !alive(daemon));
    wait("the daemon left its socket behind", 2, || !home.sock().exists());
}

#[test]
fn force_quitting_the_app_takes_its_background_service_along() {
    ends_with_app("-KILL");
}

#[test]
fn quitting_the_app_takes_its_background_service_along() {
    ends_with_app("-TERM");
}
