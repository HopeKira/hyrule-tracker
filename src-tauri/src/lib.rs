// Tauri native shell for Hyrule Tracker (海拉鲁图鉴).
// Owns the windows, menus, hotkeys and native dialogs. All tracker logic runs in a
// Node sidecar (stdio JSON-RPC) so theElectron-era backend is reused verbatim.
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder};

struct Sidecar {
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    pending: Arc<Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Result<Value, String>>>>>,
    next_id: AtomicU64,
}

fn resource_dir(app: &AppHandle) -> PathBuf {
    let base = app.path().resource_dir().expect("resource dir");
    // Tauri flattens `../data` and `../dist` resources into `_up_/`; use that as the
    // logical app dir when present (it holds data/, dist/ the sidecar expects).
    let up = base.join("_up_");
    if up.is_dir() { up } else { base }
}

fn user_data_dir() -> PathBuf {
    if let Ok(dir) = env::var("OOT_USER_DATA") {
        return PathBuf::from(dir);
    }
    let home = env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home)
        .join("Library/Application Support")
        .join("海拉鲁图鉴")
}

/// Locate a Node runtime with an absolute path. Finder-launched apps have a minimal
/// PATH (often no node at all), so relying on `"node"` from PATH crashes on startup.
/// Preference: OOT_NODE override -> node bundled in the app -> system node -> PATH.
fn find_node(base: &PathBuf) -> Result<String, String> {
    if let Ok(node) = env::var("OOT_NODE") {
        if PathBuf::from(&node).exists() { return Ok(node); }
    }
    // Bundled runtime: shipped inside Resources/binaries/node so the app is self-contained.
    let bundled = base.join("binaries/node");
    if bundled.exists() {
        return Ok(bundled.to_string_lossy().into_owned());
    }
    let candidates = [
        "/opt/homebrew/bin/node",
        "/usr/local/bin/node",
        "/usr/bin/node",
    ];
    for p in candidates {
        if PathBuf::from(p).exists() {
            return Ok(p.into());
        }
    }
    Err("no Node runtime found (bundled node missing and no system node)".into())
}

fn spawn_sidecar(app: &AppHandle) -> Result<Sidecar, String> {
    let base = app.path().resource_dir().expect("resource dir");
    let script = base.join("binaries/sidecar.cjs");
    if !script.exists() {
        return Err(format!("sidecar not found: {}", script.display()));
    }
    let app_dir = resource_dir(app);
    let data = user_data_dir();
    let snapshots = if cfg!(debug_assertions) {
        app_dir.join("fixtures/snapshots")
    } else {
        data.join("snapshots")
    };
    let node = find_node(&base)?;
    let mut child = Command::new(node)
        .arg(&script)
        .env("OOT_APP_DIR", &app_dir)
        .env("OOT_USER_DATA", &data)
        .env("OOT_SNAPSHOTS", snapshots)
        .env("OOT_VERSION", env!("CARGO_PKG_VERSION"))
        .env("OOT_DEV", if cfg!(debug_assertions) { "1" } else { "0" })
        .env("NODE_PATH", base.join("binaries/node_modules"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to start sidecar: {e}"))?;
    let stdin = child.stdin.take().ok_or("no sidecar stdin")?;
    let stdout = child.stdout.take().ok_or("no sidecar stdout")?;
    let pending: Arc<Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Result<Value, String>>>>> =
        Arc::new(Mutex::new(HashMap::new()));

    let app_handle = app.clone();
    let pending_reader = pending.clone();
    std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            let line = match line {
                Ok(l) => l,
                Err(_) => break,
            };
            let msg: Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(_) => continue,
            };
            if let Some(event) = msg.get("event").and_then(|v| v.as_str()) {
                let payload = msg.get("data").cloned().unwrap_or(Value::Null);
                let _ = app_handle.emit(event, payload);
                continue;
            }
            if let (Some(id), result, error) = (
                msg.get("id").and_then(|v| v.as_u64()),
                msg.get("result"),
                msg.get("error").and_then(|v| v.as_str()),
            ) {
                if let Some(tx) = pending_reader.lock().unwrap().remove(&id) {
                    let value = if let Some(err) = error {
                        Err(err.to_string())
                    } else {
                        Ok(result.cloned().unwrap_or(Value::Null))
                    };
                    let _ = tx.send(value);
                }
            }
        }
    });
    // Drain stderr so the pipe never fills (Node logs land in our log file anyway).
    if let Some(stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                if let Ok(l) = line {
                    eprintln!("[sidecar] {l}");
                }
            }
        });
    }

    Ok(Sidecar {
        child: Mutex::new(child),
        stdin: Mutex::new(stdin),
        pending,
        next_id: AtomicU64::new(1),
    })
}

impl Sidecar {
    fn request(&self, method: &str, args: Vec<Value>) -> tokio::sync::oneshot::Receiver<Result<Value, String>> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let line = json!({ "id": id, "method": method, "args": args }).to_string() + "\n";
        if let Err(e) = self.stdin.lock().unwrap().write_all(line.as_bytes()) {
            if let Some(tx) = self.pending.lock().unwrap().remove(&id) {
                let _ = tx.send(Err(format!("sidecar write failed: {e}")));
            }
        }
        rx
    }
}

// ---------------- native helpers ----------------

fn overlay_patch(_app: &AppHandle, settings: &Mutex<Value>, patch: &Value) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    {
        let obj = s.as_object_mut().ok_or("settings is not an object")?;
        if !obj.contains_key("overlay") {
            obj.insert("overlay".into(), json!({}));
        }
    }
    let o = s.get_mut("overlay").unwrap();
    if let Some(v) = patch.get("opacity") {
        o["opacity"] = v.clone();
    }
    if let Some(v) = patch.get("mode") {
        o["mode"] = v.clone();
    }
    Ok(())
}

// ---------------- commands ----------------

#[tauri::command]
async fn call(
    app: AppHandle,
    state: tauri::State<'_, Sidecar>,
    settings: tauri::State<'_, Mutex<Value>>,
    method: String,
    args: Vec<Value>,
) -> Result<Value, String> {
    // Commands that need native UI stay in Rust.
    match method.as_str() {
        "folder:browse" | "totk:browse" | "botw:browse" => {
            use tauri_plugin_dialog::DialogExt;
            let (title, key) = match method.as_str() {
                "folder:browse" => ("选择游戏的存档文件夹", "folder:picked"),
                "totk:browse" => ("Tears of the Kingdom", "totk:attach"),
                _ => ("Breath of the Wild", "botw:attach"),
            };
            let default = args.get(0).and_then(|v| v.as_str()).map(PathBuf::from);
            let mut builder = app.dialog().file().set_title(title);
            if let Some(d) = default {
                builder = builder.set_directory(d);
            }
            let picked = builder.blocking_pick_folder();
            let dir = match picked {
                Some(p) => p.to_string(),
                None => return Ok(state.request("state:get", vec![]).await.unwrap_or(Ok(Value::Null))?),
            };
            return state.request(key, vec![json!(dir)]).await.unwrap_or(Ok(Value::Null));
        }
        "log:open" | "snapshot:open-folder" => {
            use tauri_plugin_opener::OpenerExt;
            let key = if method == "log:open" { "paths:logDir" } else { "paths:snapshots" };
            let path = state.request(key, vec![]).await.unwrap_or(Ok(Value::Null))?;
            if let Some(p) = path.as_str() {
                let _ = fs::create_dir_all(p);
                let _ = app.opener().open_path(p, None::<&str>);
            }
            return Ok(Value::Null);
        }
        "lan:network-settings" => {
            use tauri_plugin_opener::OpenerExt;
            #[cfg(target_os = "macos")]
            let _ = app.opener().open_url("x-apple.systempreferences:com.apple.Network-Settings.extension", None::<&str>);
            #[cfg(target_os = "windows")]
            let _ = app.opener().open_url("ms-settings:network-status", None::<&str>);
            return Ok(Value::Null);
        }
        "overlay:toggle" => {
            return toggle_overlay(&app, &state, &settings).await;
        }
        "overlay:lock" => {
            return toggle_overlay_lock(&app, &state, &settings).await;
        }
        "overlay:set" => {
            if let Some(patch) = args.get(0) {
                let _ = overlay_patch(&app, &settings, patch);
                let _ = state.request("overlay:patch", vec![patch.clone()]).await.unwrap_or(Ok(Value::Null));
                apply_overlay_settings(&app, &settings);
                let _ = publish_overlay(&app, &state, &settings).await;
            }
            return Ok(Value::Null);
        }
        "hotkeys:set" => {
            if let Some(hk) = args.get(0) {
                if let Some(obj) = settings.lock().unwrap().as_object_mut() {
                    obj.insert("hotkeys".into(), hk.clone());
                }
                let _ = state.request("hotkeys:patch", vec![hk.clone()]).await.unwrap_or(Ok(Value::Null));
                let _ = register_hotkeys(&app, &state, &settings).await;
            }
            return Ok(Value::Null);
        }
        "update:now" | "update:later" | "update:install" => {
            // No auto-update in the locally-built macOS app (same as Electron).
            return Ok(Value::Null);
        }
        _ => {}
    }
    // Everything else goes to the sidecar.
    state.request(&method, args).await.unwrap_or(Err("sidecar channel closed".into()))
}

async fn publish_overlay(app: &AppHandle, sidecar: &Sidecar, settings: &Mutex<Value>) -> Result<Value, String> {
    let visible = app.get_webview_window("overlay").map(|w| w.is_visible().unwrap_or(false)).unwrap_or(false);
    let mut publish = {
        let s = settings.lock().unwrap();
        s.get("overlay").cloned().unwrap_or(json!({}))
    };
    publish["visible"] = json!(visible);
    let _ = sidecar.request("overlay:publish", vec![publish]).await.unwrap_or(Ok(Value::Null));
    Ok(Value::Null)
}

fn apply_overlay_settings(app: &AppHandle, settings: &Mutex<Value>) {
    let Some(w) = app.get_webview_window("overlay") else { return };
    let (locked, _opacity) = {
        let s = settings.lock().unwrap();
        let o = s.get("overlay").cloned().unwrap_or(json!({}));
        (o.get("locked").and_then(|v| v.as_bool()).unwrap_or(true),
         o.get("opacity").and_then(|v| v.as_f64()).unwrap_or(0.85))
    };
    let _ = _opacity; // applied by the overlay UI's CSS
    let _ = w.set_ignore_cursor_events(locked);
    let _ = w.set_resizable(!locked);
    let _ = w.set_focusable(!locked);
    // Opacity is applied in CSS by the overlay UI itself (transparent WebviewWindow).
}

async fn toggle_overlay(app: &AppHandle, sidecar: &Sidecar, settings: &Mutex<Value>) -> Result<Value, String> {
    if let Some(w) = app.get_webview_window("overlay") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
        } else {
            apply_overlay_settings(app, settings);
            let _ = w.show();
        }
    } else {
        let result = WebviewWindowBuilder::new(app, "overlay", tauri::WebviewUrl::App("index.html?overlay=1".into()))
            .title("海拉鲁图鉴 · 叠加层")
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(true)
            .visible(true)
            .inner_size(360.0, 420.0)
            .build();
        if let Ok(_) = result {
            apply_overlay_settings(app, settings);
        }
    }
    let _ = publish_overlay(app, sidecar, settings).await;
    Ok(Value::Null)
}

async fn toggle_overlay_lock(app: &AppHandle, sidecar: &Sidecar, settings: &Mutex<Value>) -> Result<Value, String> {
    let locked = {
        let mut s = settings.lock().unwrap();
        {
            let obj = s.as_object_mut().unwrap();
            if !obj.contains_key("overlay") {
                obj.insert("overlay".into(), json!({}));
            }
        }
        let o = s.get_mut("overlay").unwrap();
        let next = !o.get("locked").and_then(|v| v.as_bool()).unwrap_or(true);
        o["locked"] = json!(next);
        next
    };
    apply_overlay_settings(app, settings);
    if !locked {
        if let Some(w) = app.get_webview_window("overlay") {
            let _ = w.show();
        }
    }
    let _ = publish_overlay(app, sidecar, settings).await;
    Ok(Value::Null)
}

/// Called by the global-shortcut plugin handler for any registered combo.
pub fn on_shortcut(app: &AppHandle, shortcut: String) {
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = a.state::<Sidecar>();
        let settings = a.state::<Mutex<Value>>();
        if shortcut == "Control+Shift+L" || shortcut == "Ctrl+Shift+L" {
            let _ = toggle_overlay_lock(&a, &state, &settings).await;
        } else {
            let _ = toggle_overlay(&a, &state, &settings).await;
        }
    });
}

async fn register_hotkeys(app: &AppHandle, _sidecar: &Sidecar, _settings: &Mutex<Value>) -> Result<Value, String> {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let plugin = app.global_shortcut();
    // The combos are fixed (same as the defaults); the plugin handler dispatches them.
    let _ = plugin.register("Control+Shift+O");
    let _ = plugin.register("Control+Shift+L");
    Ok(Value::Null)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|app, shortcut, _event| {
            on_shortcut(app, shortcut.to_string());
        }).build())
        .setup(|app| {
            let handle = app.handle().clone();
            let sidecar = spawn_sidecar(&handle).map_err(|e| e)?;
            app.manage(sidecar);

            // Load persisted settings (only the pieces Rust cares about).
            let data = user_data_dir();
            let settings_file = data.join("settings.json");
            let value = fs::read_to_string(&settings_file)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .unwrap_or_else(|| json!({}));
            app.manage(Mutex::new(value));

            // Show the main window once the sidecar is ready and has state.
            let h = handle.clone();
            tauri::async_runtime::spawn(async move {
                let sidecar = h.state::<Sidecar>();
                // Wait briefly for the sidecar's `ready` event to be processed.
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                if let Some(w) = h.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
                let settings = h.state::<Mutex<Value>>();
                let _ = register_hotkeys(&h, &sidecar, &settings).await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![call])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
