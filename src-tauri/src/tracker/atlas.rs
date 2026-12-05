// Companion-map marker evaluation, ported from src/core/atlas.ts.
// The marker-to-row links and paired-flag rule changes are produced by
// scripts/export-core-data.mjs so Rust does not need to duplicate that logic.
use std::collections::HashMap;
use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{json, Value as Json};

use crate::tracker::parser::{GameDataFile, Value};

#[derive(Debug, Clone, Deserialize)]
pub struct AtlasItem {
    pub id: String,
    #[serde(default)] pub hex32: Vec<u32>,
    #[serde(default)] pub hex64: Vec<String>,
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Int(n) => *n > 0,
        Value::UInt(n) => *n > 0,
        Value::Int64(n) => *n > 0,
        Value::UInt64(n) => *n > 0,
        Value::Float(n) => *n > 0.0,
        _ => false,
    }
}

fn known(v: &Value) -> bool {
    matches!(v, Value::Bool(_) | Value::Int(_) | Value::UInt(_) | Value::Int64(_) | Value::UInt64(_) | Value::Float(_))
}

fn parse_hex64(s: &str) -> Option<u64> {
    u64::from_str_radix(s.trim_start_matches("0x").trim_start_matches("0X"), 16).ok()
}

fn evaluate_item(item: &AtlasItem, save: &GameDataFile) -> &'static str {
    let saved: Vec<&Value> = item.hex32.iter()
        .filter_map(|k| save.entries.get(k).map(|e| &e.value))
        .collect();
    let done = saved.iter().any(|v| truthy(v)) ||
        item.hex64.iter().filter_map(|h| parse_hex64(h)).any(|h| save.bool64.contains(&h));
    if done { return "done"; }
    let is_known = !item.hex64.is_empty() || saved.iter().any(|v| known(v));
    if is_known { "todo" } else { "unknown" }
}

/// Mirrors evaluateAtlasWithManual: a linked marker follows its checklist row's
/// manual tick; an unlinked marker uses its own id.
pub fn evaluate_with_manual(
    items: &[AtlasItem],
    save: &GameDataFile,
    manual: &HashSet<String>,
    links: &HashMap<String, String>,
) -> (Json, Json) {
    let mut status = serde_json::Map::new();
    let mut manual_out = serde_json::Map::new();
    for item in items {
        let base = evaluate_item(item, save);
        let tick_id = links.get(&item.id).unwrap_or(&item.id);
        let marked = manual.contains(tick_id);
        let final_status = if marked && base != "done" { "done" } else { base };
        status.insert(item.id.clone(), json!(final_status));
        if marked && base != "done" {
            manual_out.insert(item.id.clone(), json!(true));
        }
    }
    (Json::Object(status), Json::Object(manual_out))
}
