//! Prism's window and menu bar icon. All data comes from the `prism daemon`
//! over its unix socket; this process only draws it.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use prism_core::client;
use serde_json::{Value, json};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

/// A daemon this app started itself (development runs only; installed apps use a LaunchAgent).
static CHILD: Mutex<Option<Child>> = Mutex::new(None);
static STARTING: Mutex<()> = Mutex::new(());

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![snapshot, visible, history, act, sessions, session, report])
        .setup(|app| {
            std::thread::spawn(|| {
                let _ = ensure_daemon();
            });
            tray(app.handle())?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps Prism in the menu bar.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("failed to start Prism")
        .run(|app, event| match event {
            RunEvent::Reopen { .. } => show(app),
            RunEvent::Exit => {
                if let Some(mut c) = CHILD.lock().unwrap().take() {
                    let _ = c.kill();
                }
            }
            _ => {}
        });
}

// ---- commands the UI calls -------------------------------------------------

#[tauri::command]
async fn snapshot() -> Result<Value, String> {
    blocking("snapshot", json!({})).await
}

#[tauri::command]
async fn visible() -> Result<bool, String> {
    blocking("visible", json!({})).await.map(|_| true)
}

#[tauri::command]
async fn history(since: u64, until: Option<u64>) -> Result<Value, String> {
    blocking("history", json!({ "since": since, "until": until })).await
}

#[tauri::command]
async fn sessions(since: u64, until: Option<u64>) -> Result<Value, String> {
    blocking("sessions", json!({ "since": since, "until": until })).await
}

#[tauri::command]
async fn session(id: String) -> Result<Value, String> {
    blocking("session", json!({ "id": id })).await
}

#[tauri::command]
async fn report(since: u64, until: Option<u64>) -> Result<Value, String> {
    blocking("report", json!({ "since": since, "until": until })).await
}

#[tauri::command]
async fn act(params: Value) -> Result<Value, String> {
    blocking("act", params).await
}

async fn blocking(method: &'static str, params: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || call(method, params))
        .await
        .map_err(|e| e.to_string())?
}

fn call(method: &str, params: Value) -> Result<Value, String> {
    if let Some(r) = client::request(method, params.clone()) {
        return r.map_err(|e| e.to_string());
    }
    ensure_daemon()?;
    client::request(method, params)
        .ok_or_else(|| "Prism's background service is not running".to_string())?
        .map_err(|e| e.to_string())
}

// ---- daemon ----------------------------------------------------------------

/// The `prism` binary shipped next to this one (Contents/MacOS/prism), or the one on PATH.
fn prism_bin() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("prism")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("prism"))
}

fn alive() -> bool {
    client::request("ping", json!({})).is_some_and(|r| r.is_ok())
}

/// Starts the daemon if nothing answers on the socket. An installed app registers
/// it as a LaunchAgent so it keeps history while the window is closed; a dev
/// build runs it as a child that stops with the app.
fn ensure_daemon() -> Result<(), String> {
    let _guard = STARTING.lock().unwrap();
    if alive() {
        return Ok(());
    }
    let bin = prism_bin();
    let installed = std::env::current_exe().is_ok_and(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"));
    if installed {
        Command::new(&bin)
            .args(["daemon", "install"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("could not start {}: {e}", bin.display()))?;
    } else {
        // --parent: the daemon exits by itself the moment this app is gone,
        // even if the app is force-quit and never gets to run its exit handler.
        let child = Command::new(&bin)
            .args(["daemon", "--parent", &std::process::id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not start {}: {e}", bin.display()))?;
        *CHILD.lock().unwrap() = Some(child);
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(4) {
        std::thread::sleep(Duration::from_millis(100));
        if alive() {
            return Ok(());
        }
    }
    Err("Prism's background service did not start".into())
}

// ---- menu bar --------------------------------------------------------------

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let cpu = MenuItem::with_id(app, "cpu", "CPU …", false, None::<&str>)?;
    let mem = MenuItem::with_id(app, "mem", "Memory …", false, None::<&str>)?;
    let disk = MenuItem::with_id(app, "disk", "Disk …", false, None::<&str>)?;
    let attention = MenuItem::with_id(app, "attention", "", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open Prism", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Prism", true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&cpu, &mem, &disk, &attention, &sep()?, &open, &sep()?, &quit])?;

    TrayIconBuilder::with_id("prism")
        .icon_templated(Image::from_bytes(include_bytes!("../icons/tray.png"))?)
        .tooltip("Prism")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "open" => show(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    // Refresh the numbers in the menu. Cheap: one local socket read every 10 s.
    std::thread::spawn(move || {
        loop {
            if let Some(Ok(s)) = client::request("snapshot", json!({})) {
                let f = |v: &Value| v.as_f64().unwrap_or(0.0);
                const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
                let _ = cpu.set_text(format!(
                    "CPU  {:.1} of {:.0} cores",
                    f(&s["cpu"]["busy"]),
                    f(&s["cpu"]["cores"])
                ));
                let _ = mem.set_text(format!(
                    "Memory  {:.1} of {:.0} GB",
                    f(&s["memory"]["used"]) / GIB,
                    f(&s["memory"]["total"]) / GIB
                ));
                let _ = disk.set_text(format!("Disk  {:.0} GB free", f(&s["disk"]["free"]) / 1e9));
                let high = s["findings"]
                    .as_array()
                    .map_or(0, |a| a.iter().filter(|x| x["level"] == "high").count());
                let _ = attention.set_text(match high {
                    0 => "Nothing needs attention".into(),
                    1 => "1 thing needs attention".into(),
                    n => format!("{n} things need attention"),
                });
            }
            std::thread::sleep(Duration::from_secs(10));
        }
    });
    Ok(())
}
