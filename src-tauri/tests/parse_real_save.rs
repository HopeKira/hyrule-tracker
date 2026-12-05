// Integration test: parse the user's real progress.sav and check key facts against
// the values reported by the Node CLI (src/cli/sav.ts info).
use hyrule_tracker_lib::tracker::parser::parse_game_data;
use hyrule_tracker_lib::tracker::calc::{Checklist, Mapping, evaluate_save};
use std::collections::HashSet;
use std::fs;

fn save_path() -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    let base = format!("{}/Library/Application Support/MacNativeGames/OcarinaOfTime/profile/save", home);
    let entries = fs::read_dir(&base).ok()?;
    for e in entries.flatten() {
        let p = e.path().join("slot_00").join("progress.sav");
        if p.exists() { return Some(p.to_string_lossy().into_owned()); }
    }
    None
}

#[test]
fn parse_real_save_matches_node() {
    let Some(path) = save_path() else { eprintln!("no real save found, skipping"); return; };
    let bytes = fs::read(&path).unwrap();
    let g = parse_game_data(&bytes).unwrap();
    eprintln!("version=0x{:08X} entries={} bool64={} size={} warnings={}",
        g.version, g.entries.len(), g.bool64.len(), bytes.len(), g.warnings.len());
    // The real save grows as flags are collected; check format invariants rather
    // than one snapshot's exact flag count and file size.
    assert_eq!(g.version, 0x002d80eb);
    assert!(g.entries.len() >= 11_000, "entries {}", g.entries.len());
    assert!(g.bool64.len() >= 200, "bool64 {}", g.bool64.len());
    assert!(bytes.len() >= 150_000, "size {}", bytes.len());
}

#[test]
fn evaluate_real_save_produces_summary() {
    let Some(path) = save_path() else { eprintln!("no real save found, skipping"); return; };
    let bytes = fs::read(&path).unwrap();
    let g = parse_game_data(&bytes).unwrap();
    let app_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");

    // Use the pre-expanded data (post applyDescriptions + extendChecklist), exported by
    // scripts/export-core-data.mjs — exactly what the Node Controller builds in memory.
    let checklist: Checklist = serde_json::from_slice(&fs::read(app_dir.join("data/checklist.rust.json")).unwrap()).unwrap();
    let mapping: Mapping = serde_json::from_slice(&fs::read(app_dir.join("data/save-mapping.rust.json")).unwrap()).unwrap();

    let result = evaluate_save(&checklist, &mapping, &g, &HashSet::new());
    eprintln!("summary={}", serde_json::to_string(&result.summary).unwrap());
    eprintln!("categories={}", result.categories.len());
    let s = &result.summary;
    // Node/LAN RPC reported: 8 hearts, 3 heart pieces, 21 tokens, 38.9%, 158/406, Water Temple.
    assert_eq!(s.get("hearts").and_then(|v| v.as_i64()), Some(8), "hearts");
    assert_eq!(s.get("heartPiecesHeld").and_then(|v| v.as_i64()), Some(3), "heart pieces");
    assert_eq!(s.get("tokens").and_then(|v| v.as_i64()), Some(21), "tokens");
    assert_eq!(s.get("doneA").and_then(|v| v.as_i64()), Some(158), "doneA");
    assert_eq!(s.get("totalA").and_then(|v| v.as_i64()), Some(406), "totalA");
    let percent = s.get("percent").and_then(|v| v.as_f64()).unwrap_or(0.0);
    assert!((percent - 38.9).abs() < 0.05, "percent {} != 38.9", percent);
}
