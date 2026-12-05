// Current-area / player-position logic, ported from the parts of
// src/main/controller.ts, src/gamedata/live.ts, src/core/areas.ts and the
// atlasStages table in src/renderer/CompanionPages.tsx that the save-connected
// (no live memory) path actually uses.
use std::collections::HashMap;
use std::path::Path;
use std::fs;

use serde_json::{json, Value as Json};

use crate::tracker::parser::{parse_game_data, Value};

pub const STAGE_KEY: u32 = 0x1d6189da;
pub const LOCATION_KEY: u32 = 0xc458f1eb;
const CAPTION_POSITION: u32 = 0x8b26618e;
const CAPTION_YAW: u32 = 0xaccbda17;

/// Whether the OoT game process is open. This is only a process check: it does
/// not read game memory and does not need task_for_pid / extra entitlements.
pub fn game_running() -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        // The installed MacNativeGames build has this bundle path; the exact
        // executable name also covers a copy launched from another location.
        for args in [
            ["-f", "/Applications/Ocarina of Time.app/Contents/MacOS/OcarinaOfTime"],
            ["-x", "OcarinaOfTime"],
        ] {
            if let Ok(out) = Command::new("/usr/bin/pgrep").args(args).output() {
                if out.status.success() && !out.stdout.is_empty() { return true; }
            }
        }
        false
    }
    #[cfg(not(target_os = "macos"))]
    { false }
}

/// "WaterTemple" -> "Water Temple"; "Market_Child" -> "Market (child)".
pub fn pretty_area(s: &str) -> String {
    let (base, age) = if let Some(b) = s.strip_suffix("_Child") { (b, Some("child")) }
        else if let Some(b) = s.strip_suffix("_Adult") { (b, Some("adult")) }
        else { (s, None) };
    let mut out = String::with_capacity(base.len() + 4);
    let chars: Vec<char> = base.replace('_', " ").chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_ascii_uppercase() && chars[i - 1].is_ascii_lowercase() {
            out.push(' ');
        }
        out.push(c);
    }
    let out = out.trim().to_string();
    match age { Some(a) => format!("{} ({})", out, a), None => out }
}

/// stage + location list -> raw area string (mirrors areaFrom in live.ts).
pub fn area_from(stage: &str, list: &[String]) -> String {
    // progress.sav's location list starts with the detailed scene itself
    // (e.g. ["TimeTemple", "", "", ""]), not with a header to skip.
    let inner: Vec<&String> = list.iter()
        .filter(|x| !x.is_empty() && !x.starts_with('\\'))
        .collect();
    if let Some(last) = inner.last() {
        format!("{}/{}", stage, last)
    } else {
        stage.to_string()
    }
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_ascii_lowercase()).collect()
}

/// Save area string -> checklist regions it covers (mirrors regionsForArea in areas.ts).
pub fn regions_for_area(area: Option<&str>, all_regions: &[String]) -> Vec<String> {
    let Some(area) = area else { return vec![] };
    let base = area.rsplit('/').next().unwrap_or(area);
    let base = base.strip_suffix("_Child").or_else(|| base.strip_suffix("_Adult")).unwrap_or(base);
    let key = norm(base);
    if key.is_empty() { return vec![]; }
    let aliases: HashMap<&str, &[&str]> = [
        ("market", &["Hyrule Castle Town", "Temple of Time"] as &[&str]),
        ("timetemple", &["Hyrule Castle Town"]),
        ("hyrulecastle", &["Hyrule Castle", "Hyrule Castle (outside Ganon's Castle)"]),
        ("hrlcastle", &["Hyrule Castle"]),
        ("hyrulefield", &["Hyrule Field", "Hyrule Field (near Gerudo Valley)"]),
        ("hrlfield", &["Hyrule Field", "Hyrule Field (near Gerudo Valley)"]),
        ("lostwood", &["Lost Woods"]),
        ("graveyard", &["Graveyard"]),
        ("deathmountain", &["Death Mountain Trail"]),
        ("mountaintrail", &["Death Mountain Trail"]),
        ("deathmountaincrater", &["Death Mountain Crater"]),
        ("deathmtcrater", &["Death Mountain Crater"]),
        ("lakehrl", &["Lake Hylia", "Lake Hylia (Lakeside Laboratory)"]),
        ("lakehylia", &["Lake Hylia", "Lake Hylia (Lakeside Laboratory)"]),
        ("zorariver", &["Zora's River"]),
        ("zoradomain", &["Zora's Domain"]),
        ("zorafountain", &["Zora's Fountain"]),
        ("hountedwasteland", &["Haunted Wasteland (Mirage Desert)"]),
        ("hauntedwasteland", &["Haunted Wasteland (Mirage Desert)"]),
        ("insidethedekutree", &["Great Deku Tree"]),
        ("insidejabujabubelly", &["Lord Jabu-Jabu's Belly"]),
        ("insideganoncastle", &["Ganon's Castle"]),
        ("ganoncastle", &["Ganon's Castle"]),
        ("dodongocavern", &["Dodongo's Cavern"]),
    ].into_iter().collect();
    if let Some(hits) = aliases.get(key.as_str()) {
        return hits.iter().map(|s| s.to_string()).collect();
    }
    all_regions.iter().filter(|r| {
        let n = norm(r.split('(').next().unwrap_or(r));
        n == key || n.starts_with(&key) || key.starts_with(&n)
    }).cloned().collect()
}

/// scene name (stage) -> atlas place id (Spanish ids used by data/atlas.json).
pub fn place_id_for_scene(scene: &str) -> Option<&'static str> {
    let mut s = scene.trim();
    if let Some(idx) = s.rfind('/') { s = &s[idx + 1..]; }
    s = s.strip_suffix("_Adult").or_else(|| s.strip_suffix("_Child")).unwrap_or(s);
    let table: &[(&str, &str)] = &[
        ("KokiriForest", "kokiri"), ("LostWood", "perdido"), ("LostWoods", "perdido"),
        ("SacredForestMeadow", "prado"), ("HyruleField", "llanura"), ("LonLonRanch", "lonlon"),
        ("Market", "ciudadela"), ("TimeTemple", "ciudadela"), ("TempleOfTime", "ciudadela"),
        ("TempleOfTimeExterior", "ciudadela"), ("GuardHouse", "ciudadela"),
        ("HyruleCastle", "castillo"), ("KakarikoVillage", "kakariko"),
        ("Graveyard", "cementerio"), ("DeathMountainTrail", "sendero"), ("GoronCity", "goron"),
        ("DeathMountainCrater", "crater"), ("ZoraRiver", "rio"), ("ZoraDomain", "dominio"),
        ("ZoraFountain", "fuente"), ("LakeHylia", "lago"), ("GerudoValley", "valle"),
        ("GerudoFortress", "fortaleza"), ("HauntedWasteland", "desierto"), ("HountedWasteland", "desierto"),
        ("DesertColossus", "coloso"), ("InsideTheDekuTree", "deku"), ("DodongoCavern", "dodongos"),
        ("InsideJabuJabuBelly", "jabu"), ("ForestTemple", "bosque"), ("FireTemple", "fuego"),
        ("WaterTemple", "agua"), ("ShadowTemple", "sombra"), ("SpiritTemple", "espiritu"),
        ("BottomOfTheWell", "pozo"), ("IceCavern", "hielo"), ("GerudoTrainingGround", "gerudo"),
        ("InsideGanonCastle", "ganon"),
    ];
    table.iter().find(|(k, _)| *k == s).map(|(_, v)| *v)
}

fn strings_of(v: &Value) -> Vec<String> {
    match v {
        Value::Str(s) => vec![s.clone()],
        Value::VecStr(xs) => xs.clone(),
        _ => vec![],
    }
}

/// Read the current stage + location list from progress.sav.
pub fn stage_and_location(progress: &Path) -> (Option<String>, Vec<String>) {
    let Ok(bytes) = fs::read(progress) else { return (None, vec![]) };
    let Ok(g) = parse_game_data(&bytes) else { return (None, vec![]) };
    let stage = g.entries.get(&STAGE_KEY)
        .and_then(|e| strings_of(&e.value).into_iter().next())
        .filter(|s| !s.is_empty());
    let loc = g.entries.get(&LOCATION_KEY)
        .map(|e| strings_of(&e.value)).unwrap_or_default();
    (stage, loc)
}

/// Read all string values from caption.sav. It normally holds two location strings:
/// a detailed one like "TimeTemple" / "WaterTemple" and a stage one like "Market/Market_Child".
pub fn caption_strings(caption: &Path) -> Vec<String> {
    let Ok(bytes) = fs::read(caption) else { return vec![] };
    let Ok(g) = parse_game_data(&bytes) else { return vec![] };
    g.entries.values().flat_map(|e| strings_of(&e.value)).collect()
}

/// Read caption.sav's stage-area string (the one containing '/'), like readCaption in controller.ts.
pub fn caption_area(caption: &Path) -> Option<String> {
    let strs = caption_strings(caption);
    strs.iter().find(|s| s.contains('/')).cloned().or_else(|| strs.first().cloned())
}

/// The detailed location saved in caption.sav (e.g. "TimeTemple" inside the Market stage).
/// Prefers a bare known location name over the stage string that contains '/'.
pub fn caption_detail(caption: &Path) -> Option<String> {
    let strs = caption_strings(caption);
    let bare = |s: &&String| !s.contains('/') && !s.is_empty() && !s.starts_with('\\');
    // caption.sav can contain unrelated short strings. Prefer a known scene
    // name so "TimeTemple" wins over noise before it.
    strs.iter().filter(bare)
        .find(|s| place_id_for_scene(s).is_some())
        .or_else(|| strs.iter().find(bare))
        .cloned()
}

/// Read link's saved position + yaw from caption.sav.
pub fn caption_position(caption: &Path) -> Option<(f32, f32, f32, f32)> {
    let bytes = fs::read(caption).ok()?;
    let g = parse_game_data(&bytes).ok()?;
    let pos = g.entries.get(&CAPTION_POSITION)?;
    let (x, y, z) = match &pos.value {
        Value::Vec3(v) => (v.x, v.y, v.z),
        Value::Vec2(v) => (v.x, v.y, 0.0),
        _ => return None,
    };
    let yaw = g.entries.get(&CAPTION_YAW).and_then(|e| match &e.value {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f32),
        _ => None,
    }).unwrap_or(0.0);
    Some((x, y, z, yaw))
}

/// Build a minimal player object for the map: place id from scene, world coords
/// from the atlas place pin, no fine-grained in-map projection.
pub fn player_from_scene(scene: &str, atlases: &HashMap<String, Json>) -> Option<Json> {
    let place = place_id_for_scene(scene)?;
    let pin = atlases.get(place)
        .and_then(|p| p.get("pin"))
        .and_then(|p| p.get("x").zip(p.get("y")));
    let (wx, wy) = pin.map(|(x, y)| (x.as_f64().unwrap_or(0.5), y.as_f64().unwrap_or(0.5)))
        .unwrap_or((0.5, 0.5));
    Some(json!({
        "source": "save",
        "placeId": place,
        "mapId": null,
        "at": null,
        "world": { "x": wx, "y": wy },
        "yaw": 0,
        "pos": { "x": 0, "y": 0, "z": 0 },
        "scene": scene,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stage_and_location_from_real_save() {
        let Ok(home) = std::env::var("HOME") else { return };
        let path = std::path::Path::new(&home)
            .join("Library/Application Support/MacNativeGames/OcarinaOfTime/profile/save")
            .join("3881f0cbe27db3b37db8791fcb9213ab/slot_03/progress.sav");
        if !path.exists() { return; }
        let (stage, loc) = stage_and_location(&path);
        assert_eq!(stage.as_deref(), Some("Market_Child"));
        assert!(loc.iter().any(|s| s == "TimeTemple"));
        let raw = stage.as_deref().map(|st| area_from(st, &loc));
        assert_eq!(raw.as_deref(), Some("Market_Child/TimeTemple"));
        assert_eq!(raw.as_deref().map(|a| a.rsplit('/').next().unwrap_or(a)), Some("TimeTemple"));
    }
}
