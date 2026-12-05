// Evaluation of the small "detect" rules from data/save-mapping.json against a
// parsed save. Ported from src/gamedata/detect.ts.
use serde::Deserialize;
use serde_json::Value as Json;
use crate::tracker::murmur3::murmur3;
use crate::tracker::parser::{GameDataFile, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State { Yes, No, Unknown }

impl State {
    pub fn as_str(&self) -> &'static str {
        match self { State::Yes => "yes", State::No => "no", State::Unknown => "unknown" }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RuleRef {
    pub name: Option<String>,
    pub key: Option<String>,
    pub index: Option<usize>,
    pub gte: Option<f64>,
    pub lte: Option<f64>,
    pub eq: Option<Json>,
    #[serde(rename = "in")]
    pub in_list: Option<Vec<String>>,
    pub b64: Option<String>,
    pub any: Option<Vec<Rule>>,
    pub all: Option<Vec<Rule>>,
    pub count: Option<Vec<Rule>>,
    pub sum: Option<Vec<String>>,
    pub always: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Rule {
    Object(RuleRef),
}

impl Rule {
    fn r(&self) -> &RuleRef { match self { Rule::Object(r) => r } }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CounterFloor {
    pub when: Rule,
    pub value: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum CounterRule {
    Value {
        value: RuleRef,
        cap: Option<f64>,
        #[serde(rename = "pointsPer")]
        points_per: Option<f64>,
        #[serde(rename = "atLeast")]
        at_least: Option<Vec<CounterFloor>>,
    },
    CountOf {
        #[serde(rename = "countOf")]
        count_of: Vec<Rule>,
        cap: Option<f64>,
        #[serde(rename = "atLeast")]
        at_least: Option<Vec<CounterFloor>>,
    },
}

pub fn key_of(r: &RuleRef) -> Result<u32, String> {
    if let Some(k) = &r.key { return u32::from_str_radix(k.trim_start_matches("0x").trim_start_matches("0X"), 16).map_err(|e| e.to_string()); }
    if let Some(n) = &r.name { return Ok(murmur3(n)); }
    Err("rule needs name or key".into())
}

pub fn read_value<'a>(g: &'a GameDataFile, r: &RuleRef) -> Option<&'a Value> {
    let key = key_of(r).ok()?;
    let e = g.entries.get(&key)?;
    if let Some(idx) = r.index {
        if let Value::Vec(items) = &e.value { return items.get(idx); }
        if let Value::VecI32(items) = &e.value { return items.get(idx).map(|_| &e.value); }
        return None;
    }
    Some(&e.value)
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
fn num(v: &Value) -> f64 {
    match v {
        Value::Bool(b) => if *b { 1.0 } else { 0.0 },
        Value::Int(n) => *n as f64,
        Value::UInt(n) => *n as f64,
        Value::Int64(n) => *n as f64,
        Value::UInt64(n) => *n as f64,
        Value::Float(n) => *n as f64,
        _ => f64::NAN,
    }
}

pub fn evaluate(rule: &Rule, g: &GameDataFile) -> State {
    let r = rule.r();
    if let Some(always) = r.always { return if always { State::Yes } else { State::No }; }
    if let Some(b64s) = &r.b64 {
        if let Ok(k) = u64::from_str_radix(b64s.trim_start_matches("0x").trim_start_matches("0X"), 16) {
            return if g.bool64.contains(&k) { State::Yes } else { State::No };
        }
        return State::No;
    }
    if let Some(any) = &r.any {
        let states: Vec<State> = any.iter().map(|x| evaluate(x, g)).collect();
        return if states.contains(&State::Yes) { State::Yes }
            else if states.contains(&State::Unknown) { State::Unknown } else { State::No };
    }
    if let Some(all) = &r.all {
        let states: Vec<State> = all.iter().map(|x| evaluate(x, g)).collect();
        return if states.contains(&State::No) { State::No }
            else if states.contains(&State::Unknown) { State::Unknown } else { State::Yes };
    }
    if let Some(count) = &r.count {
        let states: Vec<State> = count.iter().map(|x| evaluate(x, g)).collect();
        let yes = states.iter().filter(|x| **x == State::Yes).count() as f64;
        let threshold = r.gte.unwrap_or(0.0);
        if yes >= threshold { return State::Yes; }
        let unknown = states.iter().filter(|x| **x == State::Unknown).count() as f64;
        return if yes + unknown >= threshold { State::Unknown } else { State::No };
    }
    if let Some(sum_names) = &r.sum {
        let mut total = 0.0;
        for n in sum_names {
            let rr = RuleRef { name: Some(n.clone()), key: None, index: None, gte: None, lte: None, eq: None, in_list: None, b64: None, any: None, all: None, count: None, sum: None, always: None };
            match read_value(g, &rr) { Some(v) => total += num(v), None => return State::Unknown }
        }
        return if total >= r.gte.unwrap_or(0.0) { State::Yes } else { State::No };
    }
    let v = match read_value(g, r) { Some(v) => v, None => return State::Unknown };
    if let Some(eq) = &r.eq {
        match eq {
            Json::String(s) => {
                if let Value::UInt(n) = v { return if *n == murmur3(s) { State::Yes } else { State::No }; }
                return if json_eq_value(eq, v) { State::Yes } else { State::No };
            }
            _ => return if json_eq_value(eq, v) { State::Yes } else { State::No },
        }
    }
    if let Some(in_list) = &r.in_list {
        if let Value::UInt(n) = v {
            return if in_list.iter().any(|s| murmur3(s) == *n) { State::Yes } else { State::No };
        }
        return State::No;
    }
    if r.gte.is_some() || r.lte.is_some() {
        let n = num(v);
        if let Some(gte) = r.gte { if !(n >= gte) { return State::No; } }
        if let Some(lte) = r.lte { if !(n <= lte) { return State::No; } }
        return State::Yes;
    }
    if truthy(v) { State::Yes } else { State::No }
}

fn json_eq_value(j: &Json, v: &Value) -> bool {
    match (j, v) {
        (Json::Bool(a), Value::Bool(b)) => a == b,
        (Json::Number(a), Value::Int(b)) => a.as_f64() == Some(*b as f64),
        (Json::Number(a), Value::UInt(b)) => a.as_f64() == Some(*b as f64),
        (Json::String(a), Value::Str(b)) => a == b,
        _ => false,
    }
}

pub fn evaluate_counter(c: &CounterRule, g: &GameDataFile) -> Option<f64> {
    let mut at_least_list: &[CounterFloor] = &[];
    let mut cap: Option<f64> = None;
    let mut n: Option<f64>;
    match c {
        CounterRule::Value { value, cap: c2, points_per, at_least } => {
            cap = *c2;
            at_least_list = at_least.as_deref().unwrap_or(&[]);
            n = read_value(g, value).map(num);
            if let (Some(raw), Some(per)) = (n, points_per) {
                if *per > 0.0 && raw >= *per { n = Some((raw / per).floor()); }
            }
        }
        CounterRule::CountOf { count_of, cap: c2, at_least } => {
            cap = *c2;
            at_least_list = at_least.as_deref().unwrap_or(&[]);
            let states: Vec<State> = count_of.iter().map(|r| evaluate(r, g)).collect();
            if states.contains(&State::Unknown) { n = None; }
            else { n = Some(states.iter().filter(|x| **x == State::Yes).count() as f64); }
        }
    }
    for f in at_least_list {
        if evaluate(&f.when, g) == State::Yes {
            n = Some(n.unwrap_or(0.0).max(f.value));
        }
    }
    let n = n?;
    Some(match cap { Some(c) => n.min(c), None => n })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hash_rule() {
        let g = GameDataFile { version: 0, entries: Default::default(), bool64: Default::default(), warnings: vec![] };
        let r: Rule = serde_json::from_str(r#"{"name":"X"}"#).unwrap();
        assert_eq!(evaluate(&r, &g), State::Unknown);
    }
}
