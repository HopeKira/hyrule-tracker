// Turns a parsed save + checklist + mapping into the categories and summary the UI shows.
// Ported from src/core/tracker.ts (evaluate).
use std::collections::HashMap;
use serde::Deserialize;
use serde_json::{json, Value as Json};
use crate::tracker::detect::{evaluate, evaluate_counter, read_value, Rule, CounterRule, State};
use crate::tracker::parser::GameDataFile;
use crate::tracker::murmur3::murmur3;

#[derive(Debug, Clone, Deserialize)]
pub struct ChecklistItem {
    pub id: String,
    pub number: i64,
    pub name: String,
    #[serde(default)] pub chapter: Option<String>,
    #[serde(default)] pub region: Option<String>,
    #[serde(default)] pub requirement: Option<String>,
    #[serde(rename = "iconId", default)] pub icon_id: Option<String>,
    #[serde(default)] pub new_in_remake: Option<bool>,
    #[serde(rename = "where", default)] pub where_: Option<String>,
    #[serde(default)] pub details: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChecklistCategory {
    pub id: String,
    pub label: String,
    pub part: String,
    #[serde(rename = "countsToward100")] pub counts_toward_100: bool,
    pub kind: String,
    #[serde(default)] pub max: Option<f64>,
    #[serde(default)] pub note: Option<String>,
    pub items: Vec<ChecklistItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Checklist { pub categories: Vec<ChecklistCategory> }

#[derive(Debug, Clone, Deserialize)]
pub struct MappingEntry {
    #[serde(default)] pub label: Option<String>,
    pub detect: Option<Rule>,
    #[serde(default)] pub confidence: Option<String>,
    #[serde(default)] pub evidence: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Derived {
    #[serde(rename = "maxHearts")] pub max_hearts: DerivedRef,
    #[serde(rename = "heartPiecesHeld")] pub heart_pieces_held: DerivedRef,
    #[serde(rename = "goldSkulltulaTokens")] pub gold_skulltula_tokens: DerivedRef,
    #[serde(rename = "skulltulaRewards")] pub skulltula_rewards: Rewards,
}
#[derive(Debug, Clone, Deserialize)]
pub struct DerivedRef { pub name: String, #[serde(default)] pub scale: Option<f64> }
#[derive(Debug, Clone, Deserialize)]
pub struct Rewards { pub list: Vec<(i64, String)> }

#[derive(Debug, Clone, Deserialize)]
pub struct Mapping {
    #[serde(default)] pub entries: HashMap<String, MappingEntry>,
    #[serde(default)] pub counters: HashMap<String, CounterRule>,
    pub derived: Derived,
}

/// Apply descriptions.json: adds `where` and can rename rows with a title.
pub fn apply_descriptions(mut checklist: Checklist, rows: &HashMap<String, DescRow>) -> Checklist {
    for c in &mut checklist.categories {
        for it in &mut c.items {
            if let Some(d) = rows.get(&it.id) {
                it.where_ = Some(d.where_.clone());
                if let Some(title) = &d.title {
                    it.name = if let Some(ch) = &it.chapter { format!("{}: {}", ch, title) } else { title.clone() };
                }
            }
        }
    }
    checklist
}
#[derive(Debug, Clone, Deserialize)]
pub struct DescRow { #[serde(default)] pub title: Option<String>, #[serde(rename = "where")] pub where_: String }

fn num_or_null(v: Option<&crate::tracker::parser::Value>) -> Option<f64> {
    use crate::tracker::parser::Value;
    match v {
        Some(Value::Int(n)) => Some(*n as f64),
        Some(Value::UInt(n)) => Some(*n as f64),
        Some(Value::Float(n)) => Some(*n as f64),
        Some(Value::Int64(n)) => Some(*n as f64),
        Some(Value::UInt64(n)) => Some(*n as f64),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn rule_ref(name: &str) -> crate::tracker::detect::RuleRef {
    crate::tracker::detect::RuleRef {
        name: Some(name.into()), key: None, index: None, gte: None, lte: None, eq: None,
        in_list: None, b64: None, any: None, all: None, count: None, sum: None, always: None,
    }
}

pub struct EvaluateResult {
    pub categories: Vec<Json>,
    pub summary: Json,
}

/// Evaluate the save into UI categories + summary.
/// `manual`: set of item ids ticked by hand for this slot.
pub fn evaluate_save(
    checklist: &Checklist,
    mapping: &Mapping,
    save: &GameDataFile,
    manual: &std::collections::HashSet<String>,
) -> EvaluateResult {
    let mut categories = Vec::new();
    let mut done_a = 0.0f64;
    let mut total_a = 0.0f64;

    for c in &checklist.categories {
        if c.kind == "counter" {
            let value = mapping.counters.get(&c.id).and_then(|ctr| evaluate_counter(ctr, save));
            let max = c.max.unwrap_or(0.0);
            let done = value.unwrap_or(0.0).min(max);
            if c.counts_toward_100 { done_a += done; total_a += max; }
            categories.push(json!({
                "id": c.id, "label": c.label, "part": c.part,
                "countsToward100": c.counts_toward_100, "kind": "counter",
                "note": c.note, "items": [],
                "done": done as i64, "total": max as i64,
                "value": value.map(|v| v as i64), "max": max as i64,
            }));
            continue;
        }

        let mut items = Vec::new();
        let mut done_count = 0i64;
        for it in &c.items {
            let state = mapping.entries.get(&it.id)
                .and_then(|e| e.detect.as_ref())
                .map(|r| evaluate(r, save))
                .unwrap_or(State::Unknown);
            // Items with no detect rule are "unmapped" in the UI.
            let has_rule = mapping.entries.get(&it.id).and_then(|e| e.detect.as_ref()).is_some();
            let is_manual = manual.contains(&it.id);
            let is_yes = state == State::Yes;
            let done = is_yes || is_manual;
            if done { done_count += 1; }
            let entry = mapping.entries.get(&it.id);
            items.push(json!({
                "id": it.id,
                "number": it.number,
                "name": it.name,
                "chapter": it.chapter,
                "region": it.region,
                "requirement": it.requirement,
                "details": it.details,
                "newInRemake": it.new_in_remake.unwrap_or(false),
                "iconId": it.icon_id.clone().unwrap_or_default(),
                "where": it.where_,
                "state": if has_rule { state.as_str() } else { "unmapped" },
                "manual": is_manual && !is_yes,
                "done": done,
                "confidence": entry.and_then(|e| e.confidence.clone()),
                "evidence": entry.and_then(|e| e.evidence.clone()),
            }));
        }
        if c.counts_toward_100 { done_a += done_count as f64; total_a += c.items.len() as f64; }
        categories.push(json!({
            "id": c.id, "label": c.label, "part": c.part,
            "countsToward100": c.counts_toward_100, "kind": "list",
            "note": c.note, "items": items,
            "done": done_count, "total": c.items.len(),
        }));
    }

    let d = &mapping.derived;
    let max_life = num_or_null(read_value(save, &rule_ref(&d.max_hearts.name)));
    let tokens = num_or_null(read_value(save, &rule_ref(&d.gold_skulltula_tokens.name)));
    let hearts = max_life.map(|v| v * d.max_hearts.scale.unwrap_or(1.0));
    let held = num_or_null(read_value(save, &rule_ref(&d.heart_pieces_held.name)));
    let next = tokens.and_then(|t| d.skulltula_rewards.list.iter().find(|(need, _)| *need as f64 > t));

    // Claimable rewards from the skulltula_rewards category rows.
    let mut claimable = Vec::new();
    if let Some(t) = tokens {
        if let Some(reward_cat) = categories.iter().find(|x| x.get("id") == Some(&json!("skulltula_rewards"))) {
            if let Some(items) = reward_cat.get("items").and_then(|x| x.as_array()) {
                for ((need, reward), item) in d.skulltula_rewards.list.iter().zip(items.iter()) {
                    if *need as f64 <= t
                        && item.get("done") == Some(&json!(false))
                        && item.get("state") != Some(&json!("unmapped")) {
                        claimable.push(json!({ "tokens": need, "reward": reward }));
                    }
                }
            }
        }
    }

    let percent = if total_a > 0.0 { ((done_a / total_a) * 1000.0).floor() / 10.0 } else { 0.0 };
    let summary = json!({
        "hearts": hearts.map(|v| v as i64),
        "maxHeartsPossible": 20,
        "heartPiecesHeld": held.map(|v| v as i64),
        "tokens": tokens.map(|v| v as i64),
        "nextReward": next.map(|(need, reward)| json!({ "tokens": need, "reward": reward })),
        "claimable": claimable,
        "percent": percent,
        "doneA": done_a as i64,
        "totalA": total_a as i64,
    });

    EvaluateResult { categories, summary }
}
