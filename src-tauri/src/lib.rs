pub mod tracker;

// Pure-Rust Tauri shell for Hyrule Tracker (海拉鲁图鉴). No Node sidecar.
// The Rust tracker core parses the save and computes the full AppState; the renderer
// (unchanged React) talks to it through the same `call` invoke + events as before.
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder};

use tracker::calc::{Checklist, Mapping};
use tracker::state::{compute_state, discover_save_dir, list_slots, most_recent_slot, Slot};
use tracker::atlas::{evaluate_with_manual, AtlasItem};
use tracker::location::{pretty_area, area_from, regions_for_area, stage_and_location, caption_area, caption_detail, player_from_scene, game_running};
use tracker::parse_game_data;

fn resource_dir(app: &AppHandle) -> PathBuf {
    let base = app.path().resource_dir().expect("resource dir");
    let up = base.join("_up_");
    if up.is_dir() { up } else { base }
}

fn user_data_dir() -> PathBuf {
    if let Ok(dir) = env::var("OOT_USER_DATA") { return PathBuf::from(dir); }
    let home = env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join("Library/Application Support").join("海拉鲁图鉴")
}

/// Everything the commands need. Loaded once at startup, mutated under the Mutex.
pub struct Core {
    pub checklist: Checklist,
    pub mapping: Mapping,
    pub settings: Value,
    pub state: Value,
    pub user_dir: Option<PathBuf>,
    pub active_slot: Option<String>,
    pub manual: std::collections::HashSet<String>,
    pub app_dir: PathBuf,
    pub data_dir: PathBuf,
    pub atlas_places: std::collections::HashMap<String, Value>,
    pub atlas_items: Vec<AtlasItem>,
    pub atlas_links: std::collections::HashMap<String, String>,
    pub all_regions: Vec<String>,
    pub placements: Value,
    pub world_markers: Value,
}

impl Core {
    pub fn settings_path(&self) -> PathBuf { user_data_dir().join("settings.json") }
    pub fn save_settings(&self) {
        if let Ok(s) = serde_json::to_string_pretty(&self.settings) {
            let p = self.settings_path();
            if let Some(parent) = p.parent() { let _ = fs::create_dir_all(parent); }
            let tmp = p.with_extension("json.tmp");
            if fs::write(&tmp, s).is_ok() { let _ = fs::rename(&tmp, &p); }
        }
    }
    pub fn apply_manual(&mut self) {
        self.manual.clear();
        if let Some(dir) = &self.user_dir {
            let key = dir.to_string_lossy().to_string();
            if let Some(ticks) = self.settings.get("manual").and_then(|m| m.get(&key)).and_then(|v| v.as_object()) {
                for (id, on) in ticks { if on.as_bool() == Some(true) { self.manual.insert(id.clone()); } }
            }
        }
    }
    /// (Re)load the most recent slot and rebuild the tracker state.
    pub fn refresh(&mut self) -> Result<(), String> {
        let dir = match &self.user_dir { Some(d) => d.clone(), None => {
            self.state["status"] = json!("no-folder");
            return Ok(());
        }};
        let slots = list_slots(&dir);
        let slot = most_recent_slot(&slots).cloned();
        self.apply_manual();
        let (categories, mut summary) = match &slot {
            Some(s) => compute_state(&s.progress, &self.checklist, &self.mapping, &self.manual)?,
            None => {
                self.state["status"] = json!("no-slots");
                self.state["slots"] = json!([]);
                return Ok(());
            }
        };

        // ---- Companion map markers (atlasStatus/atlasManual/atlasLinks) ----
        // The original Node controller evaluated these on every save read. Without
        // them the world map's completion disagreed with the details in a region.
        if let Some(s) = &slot {
            if let Ok(bytes) = fs::read(&s.progress) {
                if let Ok(save) = parse_game_data(&bytes) {
                    let (status, manual) = evaluate_with_manual(
                        &self.atlas_items, &save, &self.manual, &self.atlas_links,
                    );
                    self.state["atlasStatus"] = status;
                    self.state["atlasManual"] = manual;
                }
            }
        }
        self.state["atlasLinks"] = json!(self.atlas_links);

        // ---- Current area / player (save-connected path; no live memory read) ----
        // The stage in progress.sav is authoritative; caption.sav's area is the
        // "where you saved" fallback. areaFrom appends the last real location-list
        // entry (e.g. Lake Hylia inside Hyrule Field), exactly like Node's controller.
        let raw_area: Option<String> = slot.as_ref().and_then(|s| {
            let (stage, loc) = stage_and_location(&s.progress);
            let base = stage.clone().or_else(|| caption_area(&s.caption).map(|a| a.rsplit('/').next().unwrap_or(&a).to_string()));
            base.map(|st| {
                // Prefer the location list in progress.sav (Node's areaFrom); when it's
                // empty, use the detailed location in caption.sav (e.g. "TimeTemple"
                // inside the Market stage). Both give "Stage/Detail" -> prettyArea.
                let from_list = area_from(&st, &loc);
                if from_list.contains('/') { return from_list; }
                if let Some(detail) = caption_detail(&s.caption) {
                    if detail != st { return format!("{}/{}", st, detail); }
                }
                from_list
            })
        });
        let base_area = raw_area.as_deref().map(|a| a.rsplit('/').next().unwrap_or(a).to_string());
        // A closed game must not look like the player's current location. Keep the
        // saved area for display, but mark it as a save and stop following it.
        let running = game_running();
        summary["areaSource"] = json!(if running { "game-open" } else { "save-only" });
        summary["areaKey"] = json!(base_area);
        let area_regions = if running { regions_for_area(raw_area.as_deref(), &self.all_regions) } else { vec![] };
        if let Some(a) = &base_area {
            // age suffix: a place inside a stage inherits the stage's _Adult/_Child
            let age = raw_area.as_deref().and_then(|r| {
                if r.contains('/') {
                    stage_and_location(&slot.as_ref().unwrap().progress).0
                        .and_then(|st| st.strip_suffix("_Adult").map(|_| "adult").or_else(|| st.strip_suffix("_Child").map(|_| "child")))
                } else { None }
            }).unwrap_or("");
            let label = if age.is_empty() { pretty_area(a) } else { format!("{} ({})", pretty_area(a), age) };
            summary["area"] = json!(label);
        } else {
            summary["area"] = Value::Null;
        }
        if let Some(s) = &slot {
            summary["lastSavedMs"] = json!(s.saved_at_ms.unwrap_or(s.mtime_ms) as u64);
        }
        self.state["live"] = json!({
            "status": if running { "save" } else { "no-game" },
            "using": false,
        });

        // Save-position marker on the atlas (place id from scene; pin as world pos).
        // Try the detailed location first (TimeTemple -> city), then the stage.
        // Only expose it while the game is open; otherwise it reads as "current".
        let player = if running {
            slot.as_ref().and_then(|s| {
                let (stage, _) = stage_and_location(&s.progress);
                let detail = caption_detail(&s.caption);
                detail.as_deref().and_then(|d| player_from_scene(d, &self.atlas_places))
                    .or_else(|| stage.as_deref().and_then(|st| player_from_scene(st, &self.atlas_places)))
            })
        } else { None };
        self.state["player"] = json!(player);
        self.state["areaRegions"] = json!(area_regions);

        // slot list: each slot's saved area (caption is the per-slot "where you saved").
        let slot_summaries: Vec<Value> = slots.iter().map(|s: &Slot| json!({
            "name": s.name,
            "mtimeMs": s.saved_at_ms.unwrap_or(s.mtime_ms) as u64,
            "area": caption_area(&s.caption).and_then(|a| {
                let base = a.rsplit('/').next().unwrap_or(&a).to_string();
                if base.is_empty() { None } else { Some(pretty_area(&base)) }
            }),
        })).collect();
        self.state["status"] = json!("ok");
        self.state["saveDir"] = json!(dir.to_string_lossy());
        self.state["slots"] = json!(slot_summaries);
        self.state["activeSlot"] = json!(slot.as_ref().map(|s| s.name.as_str()));
        self.state["slotMode"] = json!("recent");
        self.state["categories"] = json!(categories);
        self.state["summary"] = json!(summary);
        self.state["version"] = json!(env!("CARGO_PKG_VERSION"));
        self.state["devPanel"] = json!(self.settings.get("devPanel").and_then(|v| v.as_bool()).unwrap_or(false));
        self.state["easterEggs"] = json!(self.settings.get("easterEggs").cloned().unwrap_or(json!([])));
        self.state["toasts"] = json!(self.state.get("toasts").cloned().unwrap_or(json!([])));
        self.active_slot = slot.map(|s| s.name);
        Ok(())
    }

    /// Minimal AppState skeleton so the renderer never sees missing required arrays.
    pub fn base_state(&self) -> Value {
        let o = self.settings.get("overlay").cloned().unwrap_or(json!({}));
        let hk = self.settings.get("hotkeys").cloned().unwrap_or(json!({}));
        let snapshots: Vec<Value> = fs::read_dir(user_data_dir().join("snapshots")).ok()
            .map(|rd| rd.flatten().filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.ends_with(".sav") { Some(json!({ "file": name, "label": name.trim_end_matches(".sav") })) } else { None }
            }).collect()).unwrap_or_default();
        json!({
            "status": "loading", "slots": [], "profiles": [], "slotMode": "recent",
            "categories": [], "snapshots": snapshots, "toasts": [], "easterEggs": [],
            "areaRegions": [], "available": [], "canBeAdult": false,
            "identify": [], "learnedCount": 0,
            "player": null, "summary": { "area": null },
            "devPanel": false, "version": env!("CARGO_PKG_VERSION"),
            "overlay": {
                "visible": false,
                "locked": o.get("locked").and_then(|v| v.as_bool()).unwrap_or(true),
                "opacity": o.get("opacity").and_then(|v| v.as_f64()).unwrap_or(0.85),
                "mode": o.get("mode").cloned().unwrap_or(json!("counters"))
            },
            "hotkeys": {
                "toggleOverlay": hk.get("toggleOverlay").cloned().unwrap_or(json!("Control+Shift+O")),
                "lockOverlay": hk.get("lockOverlay").cloned().unwrap_or(json!("Control+Shift+L")),
                "errors": []
            },
            "live": { "status": "off", "using": false },
            "changeLog": { "enabled": true, "dir": user_data_dir().join("logs").to_string_lossy() },
            "lan": { "enabled": false, "port": 5184, "urls": [] },
            "placements": self.placements.clone(), "worldMarkers": self.world_markers.clone(),
            "atlasStatus": {}, "atlasManual": {}, "atlasLinks": {},
        })
    }

    pub fn find_save_folders(&self) -> Vec<Value> {
        let mut out = Vec::new();
        if let Some(dir) = discover_save_dir(None) {
            let slots = list_slots(&dir);
            let newest = most_recent_slot(&slots).map(|s| s.saved_at_ms.unwrap_or(s.mtime_ms) as u64).unwrap_or(0);
            out.push(json!({ "dir": dir.to_string_lossy(), "program": "MacNativeGames", "lastSavedMs": newest }));
        }
        out
    }
}

fn load_core(app_dir: &PathBuf) -> Result<Core, String> {
    let settings: Value = fs::read_to_string(user_data_dir().join("settings.json"))
        .ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| json!({}));
    let checklist: Checklist = serde_json::from_slice(&fs::read(app_dir.join("data/checklist.rust.json"))
        .map_err(|e| format!("checklist: {}", e))?).map_err(|e| format!("checklist json: {}", e))?;
    let mapping: Mapping = serde_json::from_slice(&fs::read(app_dir.join("data/save-mapping.rust.json"))
        .map_err(|e| format!("mapping: {}", e))?).map_err(|e| format!("mapping json: {}", e))?;
    let save_dir = settings.get("saveDir").and_then(|v| v.as_str());
    let user_dir = discover_save_dir(save_dir);
    // atlas places (save-position marker) and marker rules (map tick status).
    // The marker-to-row links are exported once by export-core-data.mjs.
    let atlas_json: Value = fs::read(app_dir.join("data/atlas.json"))
        .ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}));
    let atlas_places: std::collections::HashMap<String, Value> = atlas_json.get("places")
        .and_then(|p| p.as_array().cloned())
        .map(|arr| arr.into_iter().filter_map(|x| {
            let id = x.get("id")?.as_str()?.to_string();
            Some((id, x))
        }).collect()).unwrap_or_default();
    let atlas_items: Vec<AtlasItem> = atlas_json.get("items").cloned()
        .and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let atlas_links: std::collections::HashMap<String, String> = fs::read(app_dir.join("data/atlas-links.rust.json"))
        .ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let all_regions: Vec<String> = {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for cat in &checklist.categories {
            for it in &cat.items {
                if let Some(ch) = &it.chapter {
                    if seen.insert(ch.clone()) { out.push(ch.clone()); }
                }
            }
        }
        out
    };
    // placements (chests/notes/scarecrows/grottos) and world markers power the
    // companion map. They're static data the renderer reads directly.
    let companion: Value = fs::read(app_dir.join("data/companion.json"))
        .ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}));
    let placements = json!({
        "chests": companion.get("chests").cloned().unwrap_or_else(|| json!([])),
        "fairy_thoughts": companion.get("notes").cloned().unwrap_or_else(|| json!([])),
        "scarecrow_spots": companion.get("scarecrows").cloned().unwrap_or_else(|| json!([])),
        "grottos": companion.get("grottos").cloned().unwrap_or_else(|| json!([])),
    });
    let world_markers: Value = fs::read(app_dir.join("data/world-markers.json"))
        .ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}));
    let mut core = Core {
        checklist, mapping, settings, state: Value::Null, user_dir,
        active_slot: None, manual: std::collections::HashSet::new(),
        app_dir: app_dir.clone(), data_dir: app_dir.join("data"),
        atlas_places, atlas_items, atlas_links, all_regions, placements, world_markers,
    };
    core.state = core.base_state();
    let _ = core.refresh();
    Ok(core)
}

// ---------------- overlay / hotkeys (native, unchanged behaviour) ----------------

fn apply_overlay_settings(app: &AppHandle, core: &Core) {
    let Some(w) = app.get_webview_window("overlay") else { return };
    let o = core.settings.get("overlay").cloned().unwrap_or(json!({}));
    let locked = o.get("locked").and_then(|v| v.as_bool()).unwrap_or(true);
    let _ = w.set_ignore_cursor_events(locked);
    let _ = w.set_resizable(!locked);
    let _ = w.set_focusable(!locked);
}

fn publish_overlay(app: &AppHandle, core: &Core) {
    let visible = app.get_webview_window("overlay").map(|w| w.is_visible().unwrap_or(false)).unwrap_or(false);
    let Some(o) = core.state.get("overlay") else { return };
    let mut publish = o.clone();
    publish["visible"] = json!(visible);
    let _ = app.emit("state", core.state.clone());
    let _ = publish;
}

pub fn toggle_overlay(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("overlay") {
        if w.is_visible().unwrap_or(false) { let _ = w.hide(); }
        else {
            if let Some(core) = app.try_state::<Mutex<Core>>() { apply_overlay_settings(app, &core.lock().unwrap()); }
            let _ = w.show();
        }
    } else {
        let result = WebviewWindowBuilder::new(app, "overlay", tauri::WebviewUrl::App("index.html?overlay=1".into()))
            .title("海拉鲁图鉴 · 叠加层").decorations(false).transparent(true)
            .always_on_top(true).skip_taskbar(true).resizable(true).visible(true)
            .inner_size(360.0, 420.0).build();
        if result.is_ok() {
            if let Some(core) = app.try_state::<Mutex<Core>>() { apply_overlay_settings(app, &core.lock().unwrap()); }
        }
    }
    if let Some(core) = app.try_state::<Mutex<Core>>() { publish_overlay(app, &core.lock().unwrap()); }
}

pub fn toggle_overlay_lock(app: &AppHandle) {
    let mut toggled = false;
    if let Some(core) = app.try_state::<Mutex<Core>>() {
        let mut c = core.lock().unwrap();
        {
            let obj = c.settings.as_object_mut().unwrap();
            if !obj.contains_key("overlay") { obj.insert("overlay".into(), json!({})); }
        }
        let o = c.settings.get_mut("overlay").unwrap();
        let next = !o.get("locked").and_then(|v| v.as_bool()).unwrap_or(true);
        o["locked"] = json!(next);
        toggled = next;
        c.save_settings();
        apply_overlay_settings(app, &c);
    }
    if !toggled { if let Some(w) = app.get_webview_window("overlay") { let _ = w.show(); } }
    if let Some(core) = app.try_state::<Mutex<Core>>() { publish_overlay(app, &core.lock().unwrap()); }
}

pub fn on_shortcut(app: &AppHandle, shortcut: String) {
    if shortcut.contains('L') { toggle_overlay_lock(app); } else { toggle_overlay(app); }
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
            let dir = resource_dir(&handle);
            let core = load_core(&dir).map_err(|e| e.to_string())?;
            // Write a small startup summary for diagnostics (no Node, no sidecar).
            {
                let diag = json!({
                    "status": core.state.get("status"),
                    "saveDir": core.state.get("saveDir"),
                    "slots": core.state.get("slots").and_then(|v| v.as_array()).map(|a| a.len()),
                    "slotDetails": core.state.get("slots"),
                    "categories": core.state.get("categories").and_then(|v| v.as_array()).map(|a| a.len()),
                    "summary": core.state.get("summary"),
                    "player": core.state.get("player"),
                    "areaRegions": core.state.get("areaRegions"),
                    "live": core.state.get("live"),
                    "atlasStatus": core.state.get("atlasStatus"),
                    "atlasManual": core.state.get("atlasManual"),
                    "atlasLinks": core.state.get("atlasLinks"),
                });
                let _ = fs::write(user_data_dir().join("startup-state.json"), serde_json::to_string_pretty(&diag).unwrap_or_default());
            }
            app.manage(Mutex::new(core));
            let _ = handle.emit("state", handle.state::<Mutex<Core>>().lock().unwrap().state.clone());

            // Poll the active save for changes and refresh (Save-connected behaviour).
            let h = handle.clone();
            std::thread::spawn(move || {
                let mut last_mtime = 0u128;
                loop {
                    std::thread::sleep(Duration::from_millis(1500));
                    let mut changed = false;
                    if let Some(core) = h.try_state::<Mutex<Core>>() {
                        let mut c = core.lock().unwrap();
                        if let Some(slot) = &c.active_slot {
                            if let Some(dir) = &c.user_dir {
                                if let Ok(meta) = fs::metadata(dir.join(slot).join("progress.sav")) {
                                    if let Ok(t) = meta.modified().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).map_err(|_| std::io::Error::other("time"))) {
                                        let m = t.as_millis();
                                        if m != last_mtime { last_mtime = m; changed = true; }
                                    }
                                }
                            } else { changed = true; }
                        } else { changed = true; }
                        if changed {
                            if c.refresh().is_ok() { let _ = h.emit("state", c.state.clone()); }
                        }
                    }
                }
            });

            // Register hotkeys and show the main window.
            let h = handle.clone();
            tauri::async_runtime::spawn(async move {
                use tauri_plugin_global_shortcut::GlobalShortcutExt;
                let _ = h.global_shortcut().register("Control+Shift+O");
                let _ = h.global_shortcut().register("Control+Shift+L");
                if let Some(w) = h.get_webview_window("main") {
                    let _ = w.show(); let _ = w.set_focus();
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![commands::call])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

pub mod commands;
