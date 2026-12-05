// The single `call` invoke command mirrors the Electron preload's window.tracker API.
// Native-only operations use Tauri plugins; everything else works directly on Core.
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::{toggle_overlay, toggle_overlay_lock, Core};
use crate::tracker::state::discover_save_dir;

fn is_string(v: &Value, max: usize) -> Option<String> {
    v.as_str().filter(|s| s.len() <= max).map(|s| s.to_string())
}

#[tauri::command]
pub async fn call(
    app: AppHandle,
    core: tauri::State<'_, Mutex<Core>>,
    method: String,
    args: Vec<Value>,
) -> Result<Value, String> {
    let a0 = args.get(0).cloned().unwrap_or(Value::Null);

    // Commands that need a native dialog / window / OS shell.
    match method.as_str() {
        "folder:browse" | "totk:browse" | "botw:browse" => {
            use tauri_plugin_dialog::DialogExt;
            let title = match method.as_str() {
                "folder:browse" => "选择游戏的存档文件夹",
                "totk:browse" => "Tears of the Kingdom",
                _ => "Breath of the Wild",
            };
            let mut b = app.dialog().file().set_title(title);
            if let Some(p) = a0.as_str() { b = b.set_directory(PathBuf::from(p)); }
            if let Some(p) = b.blocking_pick_folder() {
                let c = core.lock().unwrap();
                return Ok(c.state.clone());
            }
            return Ok(core.lock().unwrap().state.clone());
        }
        "log:open" | "snapshot:open-folder" => {
            use tauri_plugin_opener::OpenerExt;
            let dir = if method == "log:open" {
                crate::user_data_dir().join("logs")
            } else {
                let c = core.lock().unwrap();
                c.app_dir.join("snapshots")
            };
            let _ = fs::create_dir_all(&dir);
            let _ = app.opener().open_path(dir.to_string_lossy().as_ref(), None::<&str>);
            return Ok(Value::Null);
        }
        "lan:network-settings" => {
            use tauri_plugin_opener::OpenerExt;
            #[cfg(target_os = "macos")]
            let _ = app.opener().open_url("x-apple.systempreferences:com.apple.Network-Settings.extension", None::<&str>);
            return Ok(Value::Null);
        }
        "overlay:toggle" => { toggle_overlay(&app); return Ok(Value::Null); }
        "overlay:lock" => { toggle_overlay_lock(&app); return Ok(Value::Null); }
        "update:now" | "update:later" | "update:install" => return Ok(Value::Null),
        _ => {}
    }

    let mut c = core.lock().unwrap();
    let result = match method.as_str() {
        "state:get" => c.state.clone(),
        "update:get" => json!({ "status": "idle" }),
        "prefs:get" => c.settings.get("ui").cloned().unwrap_or(json!({
            "hideCollected": false, "hiddenCategories": [], "collapsed": [],
            "showParts": { "B": true, "C": false }
        })),
        "prefs:set" => {
            if let Some(obj) = c.settings.as_object_mut() { obj.insert("ui".into(), a0.clone()); }
            c.save_settings();
            c.settings.get("ui").cloned().unwrap_or(a0)
        }
        "locale:set" => {
            if let Some(locale) = a0.as_str() {
                if let Some(obj) = c.settings.as_object_mut() { obj.insert("locale".into(), json!(locale)); }
                c.save_settings();
                let _ = app.emit("locale", locale);
            }
            Value::Null
        }
        "slot:pin" => {
            let pinned: Value = if a0.is_null() { Value::Null } else {
                is_string(&a0, 100).map(Value::String).unwrap_or(Value::Null)
            };
            if let Some(obj) = c.settings.as_object_mut() { obj.insert("pinnedSlot".into(), pinned); }
            c.save_settings();
            c.state.clone()
        }
        "profile:select" => c.state.clone(),
        "manual:toggle" => {
            if let Some(id) = is_string(&a0, 500) {
                let Some(dir) = c.user_dir.clone() else { return Ok(Value::Null); };
                let key = dir.to_string_lossy().to_string();
                let on = !c.manual.contains(&id);
                if on { c.manual.insert(id.clone()); } else { c.manual.remove(&id); }
                {
                    let obj = c.settings.as_object_mut().unwrap();
                    let manual = obj.entry("manual").or_insert_with(|| json!({}));
                    let slot = manual.as_object_mut().unwrap().entry(key).or_insert_with(|| json!({}));
                    slot.as_object_mut().unwrap().insert(id, json!(on));
                }
                c.save_settings();
                if c.refresh().is_ok() { let _ = app.emit("state", c.state.clone()); }
            }
            Value::Null
        }
        "easter-eggs:set" => {
            let id = a0.as_str().unwrap_or("");
            let found = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
            let list = c.settings.as_object_mut().unwrap().entry("easterEggs").or_insert_with(|| json!([]));
            if let Some(arr) = list.as_array_mut() {
                if found && !arr.iter().any(|x| x.as_str() == Some(id)) { arr.push(json!(id)); }
                if !found { arr.retain(|x| x.as_str() != Some(id)); }
            }
            c.save_settings();
            json!(found)
        }
        "dev:set" => {
            let on = a0.as_bool().unwrap_or(false);
            if let Some(obj) = c.settings.as_object_mut() { obj.insert("devPanel".into(), json!(on)); }
            c.save_settings();
            c.state["devPanel"] = json!(on);
            let _ = app.emit("state", c.state.clone());
            Value::Null
        }
        "log:set" => {
            let on = a0.as_bool().unwrap_or(false);
            if let Some(obj) = c.settings.as_object_mut() { obj.insert("changeLog".into(), json!({"enabled": on})); }
            c.save_settings();
            Value::Null
        }
        "setChangeLog" => Value::Null,
        "snapshot:take" | "identify:answer" | "identify:skip" | "identify:forget" | "totk:pin"
        | "totk:mark" | "botw:pin" | "botw:mark" | "hotkeys:patch" | "overlay:patch" => Value::Null,
        "identify:export" => json!("Only available when running from source"),
        "folder:find" => json!(c.find_save_folders()),
        "folder:select" | "folder:picked" => {
            if let Some(dir) = is_string(&a0, 4096) {
                if PathBuf::from(&dir).is_dir() {
                    if let Some(obj) = c.settings.as_object_mut() {
                        obj.insert("saveDir".into(), json!(dir));
                        obj.insert("manualSaveDir".into(), json!(true));
                    }
                    c.save_settings();
                    c.user_dir = Some(PathBuf::from(&dir));
                    let _ = c.refresh();
                }
            }
            c.state.clone()
        }
        "folder:scan" | "progress:refresh" | "totk:refresh" | "botw:refresh" => {
            if method == "progress:refresh" { c.user_dir = discover_save_dir(c.settings.get("saveDir").and_then(|v| v.as_str())); }
            let _ = c.refresh();
            let _ = app.emit("state", c.state.clone());
            c.state.clone()
        }
        "totk:browse" | "botw:browse" => Value::Null,
        "snapshot:open-folder" => Value::Null,
        "lan:set" => {
            let on = a0.as_bool().unwrap_or(false);
            if let Some(obj) = c.settings.as_object_mut() { obj.insert("lan".into(), json!({"enabled": on, "port": 5184})); }
            c.save_settings();
            json!({ "enabled": on, "port": 5184, "urls": [] })
        }
        "lan:check" => c.state.get("lan").cloned().unwrap_or(json!({"enabled": false, "port": 5184, "urls": []})),
        "overlay:set" => {
            if let Some(patch) = args.get(0) {
                let o = c.settings.as_object_mut().unwrap().entry("overlay").or_insert_with(|| json!({}));
                if let Some(v) = patch.get("opacity") { o.as_object_mut().unwrap().insert("opacity".into(), v.clone()); }
                if let Some(v) = patch.get("mode") { o.as_object_mut().unwrap().insert("mode".into(), v.clone()); }
                c.save_settings();
                if let Some(st) = c.state.get_mut("overlay") {
                    if let Some(v) = patch.get("mode") { st.as_object_mut().unwrap().insert("mode".into(), v.clone()); }
                    if let Some(v) = patch.get("opacity") { st.as_object_mut().unwrap().insert("opacity".into(), v.clone()); }
                }
                let _ = app.emit("state", c.state.clone());
            }
            Value::Null
        }
        "hotkeys:set" => {
            if let Some(hk) = args.get(0) {
                if let Some(obj) = c.settings.as_object_mut() { obj.insert("hotkeys".into(), hk.clone()); }
                c.save_settings();
                if let Some(st) = c.state.get_mut("hotkeys") {
                    if let Some(v) = hk.get("toggleOverlay") { st.as_object_mut().unwrap().insert("toggleOverlay".into(), v.clone()); }
                    if let Some(v) = hk.get("lockOverlay") { st.as_object_mut().unwrap().insert("lockOverlay".into(), v.clone()); }
                }
                let _ = app.emit("state", c.state.clone());
            }
            Value::Null
        }
        _ => Value::Null,
    };
    Ok(result)
}
