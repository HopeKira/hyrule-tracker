// Save discovery + slot management + AppState construction, in pure Rust.
// Ported from src/gamedata/saves.ts and the relevant parts of src/main/controller.ts.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value as Json};

use crate::tracker::calc::{Checklist, Mapping, evaluate_save};
use crate::tracker::parser::parse_game_data;

#[derive(Debug, Clone)]
pub struct Slot {
    pub name: String,
    pub progress: PathBuf,
    pub caption: PathBuf,
    pub mtime_ms: u128,
    pub saved_at_ms: Option<u128>,
}

/// A user folder holds slot_* dirs: <...>/save/<32-hex user id>/
fn is_user_folder(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else { return false };
    entries.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        is_slot_name(&n) && dir.join(&n).join("progress.sav").is_file()
    })
}

fn is_slot_name(n: &str) -> bool {
    let lower = n.to_ascii_lowercase();
    if !lower.starts_with("slot_") { return false; }
    let rest = &lower[5..];
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
}

fn find_slot_00(dir: &Path) -> Option<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else { return None };
    for e in entries.flatten() {
        if e.file_type().ok()?.is_dir() {
            let p = e.path();
            if is_user_folder(&p) { return Some(p); }
        }
    }
    None
}

/// Recursively find a save folder from a known root (bounded depth), returning user dirs.
fn find_user_dirs(root: &Path, max_depth: usize, out: &mut Vec<PathBuf>) {
    if is_user_folder(root) {
        if !out.contains(&root.to_path_buf()) { out.push(root.to_path_buf()); }
        return;
    }
    if max_depth == 0 { return; }
    let Ok(entries) = fs::read_dir(root) else { return };
    for e in entries.flatten() {
        if !e.file_type().map(|t| t.is_dir()).unwrap_or(false) { continue; }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name.starts_with('$') || is_slot_name(&name) { continue; }
        find_user_dirs(&e.path(), max_depth - 1, out);
    }
}

/// Discover the MacNativeGames/OcarinaOfTime save folder.
pub fn discover_save_dir(settings_save_dir: Option<&str>) -> Option<PathBuf> {
    // 1) Explicit setting wins.
    if let Some(dir) = settings_save_dir {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            if is_user_folder(&p) { return Some(p); }
            if let Some(found) = find_slot_00(&p) { return Some(found); }
        }
    }
    // 2) Known macOS locations.
    let home = std::env::var("HOME").ok()?;
    let candidates = [
        format!("{}/Library/Application Support/MacNativeGames/OcarinaOfTime/profile/save", home),
        format!("{}/Library/Application Support/nxnative", home),
    ];
    for c in candidates {
        let root = PathBuf::from(c);
        if !root.exists() { continue; }
        // Direct user folder (contains slot_*).
        if is_user_folder(&root) { return Some(root); }
        // Otherwise search a few levels for slot_00 holders.
        let mut dirs = Vec::new();
        find_user_dirs(&root, 4, &mut dirs);
        if let Some(d) = dirs.into_iter().max_by_key(|d| {
            list_slots(d).iter().map(|s| s.saved_at_ms.unwrap_or(s.mtime_ms)).max().unwrap_or(0)
        }) { return Some(d); }
    }
    None
}

pub fn list_slots(user_dir: &Path) -> Vec<Slot> {
    let Ok(entries) = fs::read_dir(user_dir) else { return vec![] };
    let mut names: Vec<String> = entries.flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| is_slot_name(n))
        .collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let dir = user_dir.join(&name);
        let progress = dir.join("progress.sav");
        let Ok(st) = fs::metadata(&progress) else { continue };
        if !st.is_file() { continue; }
        let mtime_ms = st.modified().ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis()).unwrap_or(0);
        let caption = dir.join("caption.sav");
        let saved_at_ms = read_save_time(&caption);
        out.push(Slot { name, progress, caption, mtime_ms, saved_at_ms });
    }
    out
}

/// Read the in-game save time from caption.sav's record table (a few known key hashes).
/// Mirrors readSaveTime in saves.ts: the six fields are year/month/day/hour/minute/second.
const TIME_FIELDS: &[u32] = &[0x9811a3f7, 0xdfd840d3, 0xbd46f485, 0x23f3d75e, 0x27853bf7, 0x5ee50bed];
const MAGIC: u32 = 0x01020304;

/// Days from civil date to Unix epoch (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = m + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn read_save_time(caption: &Path) -> Option<u128> {
    let bytes = fs::read(caption).ok()?;
    if bytes.len() < 0x2a0 { return None; }
    let magic = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
    let table_len = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
    if magic != MAGIC || table_len != 0x2a0 { return None; }
    let mut values = std::collections::HashMap::new();
    let mut o = 0x28;
    while o + 8 <= table_len {
        let hash = u32::from_le_bytes(bytes[o..o+4].try_into().ok()?);
        let value = u32::from_le_bytes(bytes[o+4..o+8].try_into().ok()?);
        values.insert(hash, value as i64);
        o += 8;
    }
    let year = *values.get(&TIME_FIELDS[0])?;
    let month = *values.get(&TIME_FIELDS[1])?;
    let day = *values.get(&TIME_FIELDS[2])?;
    let hour = *values.get(&TIME_FIELDS[3])?;
    let minute = *values.get(&TIME_FIELDS[4])?;
    let sec = values.get(&TIME_FIELDS[5]).copied().unwrap_or(0);
    if !(1980..=2107).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day)
        || hour > 23 || minute > 59 || sec > 59 { return None; }
    let days = days_from_civil(year, month, day);
    let millis = (days * 86400 + hour * 3600 + minute * 60 + sec) * 1000;
    if millis < 0 { return None; }
    Some(millis as u128)
}

pub fn most_recent_slot(slots: &[Slot]) -> Option<&Slot> {
    slots.iter().max_by_key(|s| {
        (s.saved_at_ms.unwrap_or(s.mtime_ms), s.mtime_ms, s.name.clone())
    })
}

/// Build the categories + summary for a given save file, with manual ticks.
pub fn compute_state(
    progress: &Path,
    checklist: &Checklist,
    mapping: &Mapping,
    manual: &HashSet<String>,
) -> Result<(Vec<Json>, Json), String> {
    let bytes = fs::read(progress).map_err(|e| format!("read save: {}", e))?;
    let save = parse_game_data(&bytes).map_err(|e| format!("parse save: {}", e))?;
    let result = evaluate_save(checklist, mapping, &save, manual);
    Ok((result.categories, result.summary))
}
