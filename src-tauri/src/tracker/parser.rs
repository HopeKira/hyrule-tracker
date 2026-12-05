// Parser for Nintendo "GameData" save containers (progress.sav, caption.sav, ...)
// as used by the Switch 2 Ocarina of Time remake. Ported from src/gamedata/parser.ts.
//   All little-endian. Layout:
//     0x00 u32 magic 0x01020304
//     0x04 u32 format version (0x002D80EB)
//     0x08 u32 end of record table = start of data area
//     0x28.. 8-byte records (u32 hash, u32 value), grouped by type via hash-0 separators.
use std::collections::{HashMap, HashSet};
use crate::tracker::murmur3::hex32;

pub const MAGIC: u32 = 0x01020304;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i32),
    Float(f32),
    UInt(u32),
    Str(String),
    Vec(Vec<Value>),
    VecBool(Vec<bool>),
    VecI32(Vec<i32>),
    VecF32(Vec<f32>),
    VecU32(Vec<u32>),
    VecU64(Vec<u64>),
    VecStr(Vec<String>),
    VecVec3(Vec<Vec3>),
    Vec2(Vec2),
    Vec3(Vec3),
    Bytes(Vec<u8>),
    Int64(i64),
    UInt64(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Vec2 { pub x: f32, pub y: f32 }
#[derive(Debug, Clone, PartialEq)]
pub struct Vec3 { pub x: f32, pub y: f32, pub z: f32 }

#[derive(Debug, Clone)]
pub struct Entry {
    pub hash: u32,
    pub type_name: String,
    pub value: Value,
}

#[derive(Debug)]
pub struct GameDataFile {
    pub version: u32,
    pub entries: HashMap<u32, Entry>,
    /// 64-bit keys that are set (Bool64bitKey section). Only true keys are stored.
    pub bool64: HashSet<u64>,
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub struct ParseError(pub String);
impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.0) }
}
impl std::error::Error for ParseError {}

fn u32le(b: &[u8], o: usize) -> Result<u32, ParseError> {
    if o + 4 > b.len() { return Err(ParseError("read past end".into())); }
    Ok(u32::from_le_bytes([b[o], b[o+1], b[o+2], b[o+3]]))
}
fn i32le(b: &[u8], o: usize) -> Result<i32, ParseError> { Ok(u32le(b, o)? as i32) }
fn f32le(b: &[u8], o: usize) -> Result<f32, ParseError> { Ok(f32::from_bits(u32le(b, o)?)) }
fn u64le(b: &[u8], o: usize) -> Result<u64, ParseError> {
    let lo = u32le(b, o)? as u64; let hi = u32le(b, o + 4)? as u64;
    Ok(lo | (hi << 32))
}
fn i64le(b: &[u8], o: usize) -> Result<i64, ParseError> { Ok(u64le(b, o)? as i64) }

const TYPE_NAMES: &[&str] = &[
    "Bool", "BoolArray", "Int", "IntArray", "Float", "FloatArray", "Enum", "EnumArray",
    "Vector2", "Vector2Array", "Vector3", "Vector3Array",
    "String16", "String16Array", "String32", "String32Array", "String64", "String64Array",
    "Binary", "BinaryArray", "UInt", "UIntArray", "Int64", "Int64Array", "UInt64", "UInt64Array",
    "WString16", "WString16Array", "WString32", "WString32Array", "WString64", "WString64Array",
    "Bool64bitKey",
];

fn is_inline(t: &str) -> bool { matches!(t, "Bool" | "Int" | "Float" | "Enum" | "UInt") }

fn element_size(t: &str) -> Option<usize> {
    match t {
        "IntArray" | "FloatArray" | "EnumArray" | "UIntArray" => Some(4),
        "Vector2" | "Vector2Array" => Some(8),
        "Vector3" | "Vector3Array" => Some(12),
        "String16" | "String16Array" => Some(16),
        "String32" | "String32Array" => Some(32),
        "String64" | "String64Array" => Some(64),
        "WString16" | "WString16Array" => Some(32),
        "WString32" | "WString32Array" => Some(64),
        "WString64" | "WString64Array" => Some(128),
        "Int64" | "Int64Array" | "UInt64" | "UInt64Array" => Some(8),
        _ => None,
    }
}

fn cstr(b: &[u8], o: usize, len: usize) -> String {
    let s = &b[o..(o + len).min(b.len())];
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    // Some strings start with NUL but hold text after it; keep that text.
    if end == 0 && s.iter().any(|&c| c != 0) {
        let rest = &s[1..];
        let e2 = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
        return format!("\0{}", String::from_utf8_lossy(&rest[..e2]));
    }
    String::from_utf8_lossy(&s[..end]).into_owned()
}

fn wstr(b: &[u8], o: usize, len: usize) -> String {
    let s = &b[o..(o + len).min(b.len())];
    let mut end = s.len();
    let mut i = 0;
    while i + 1 < s.len() {
        if s[i] == 0 && s[i + 1] == 0 { end = i; break; }
        i += 2;
    }
    let units: Vec<u16> = s[..end].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

fn read_scalar(b: &[u8], t: &str, o: usize) -> Result<Value, ParseError> {
    match t {
        "IntArray" => Ok(Value::Int(i32le(b, o)?)),
        "FloatArray" => Ok(Value::Float(f32le(b, o)?)),
        "EnumArray" | "UIntArray" => Ok(Value::UInt(u32le(b, o)?)),
        "Vector2" | "Vector2Array" => Ok(Value::Vec2(Vec2 { x: f32le(b, o)?, y: f32le(b, o + 4)? })),
        "Vector3" | "Vector3Array" => Ok(Value::Vec3(Vec3 { x: f32le(b, o)?, y: f32le(b, o + 4)?, z: f32le(b, o + 8)? })),
        "Int64" | "Int64Array" => Ok(Value::Int64(i64le(b, o)?)),
        "UInt64" | "UInt64Array" => Ok(Value::UInt64(u64le(b, o)?)),
        "String16" | "String16Array" => Ok(Value::Str(cstr(b, o, 16))),
        "String32" | "String32Array" => Ok(Value::Str(cstr(b, o, 32))),
        "String64" | "String64Array" => Ok(Value::Str(cstr(b, o, 64))),
        "WString16" | "WString16Array" => Ok(Value::Str(wstr(b, o, 32))),
        "WString32" | "WString32Array" => Ok(Value::Str(wstr(b, o, 64))),
        "WString64" | "WString64Array" => Ok(Value::Str(wstr(b, o, 128))),
        _ => Err(ParseError(format!("no scalar reader for {}", t))),
    }
}

fn decode_inline(t: &str, v: u32) -> Value {
    match t {
        "Bool" => Value::Bool(v != 0),
        "Int" => Value::Int(v as i32),
        "Float" => Value::Float(f32::from_bits(v)),
        _ => Value::UInt(v),
    }
}

fn decode_at(b: &[u8], t: &str, off: usize) -> Result<(Value, usize), ParseError> {
    if t == "Binary" {
        let size = u32le(b, off)? as usize;
        let end = off + 4 + size;
        if end > b.len() { return Err(ParseError("binary past end".into())); }
        return Ok((Value::Bytes(b[off+4..end].to_vec()), end));
    }
    if t == "BoolArray" {
        let count = u32le(b, off)? as usize;
        let words = (count + 31) / 32;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let word = u32le(b, off + 4 + (i >> 5) * 4)?;
            out.push(((word >> (i & 31)) & 1) == 1);
        }
        return Ok((Value::VecBool(out), off + 4 + words * 4));
    }
    if t == "BinaryArray" {
        let count = u32le(b, off)? as usize;
        let mut o = off + 4;
        let mut out = Vec::new();
        for _ in 0..count {
            let size = u32le(b, o)? as usize;
            o += 4;
            if o + size > b.len() { return Err(ParseError("binary array past end".into())); }
            out.push(Value::Bytes(b[o..o+size].to_vec()));
            o += size;
        }
        return Ok((Value::Vec(out), o));
    }
    let size = element_size(t).ok_or_else(|| ParseError(format!("unsupported type {}", t)))?;
    if t.ends_with("Array") {
        let count = u32le(b, off)? as usize;
        // Group array element types into their dedicated Value variants.
        let mut out = Vec::with_capacity(count);
        for i in 0..count { out.push(read_scalar(b, t, off + 4 + i * size)?); }
        let v = match t {
            "BoolArray" => Value::VecBool(out.iter().map(|x| matches!(x, Value::Bool(true))).collect()),
            "IntArray" => Value::VecI32(out.iter().filter_map(|x| if let Value::Int(n)=x {Some(*n)} else {None}).collect()),
            "FloatArray" => Value::VecF32(out.iter().filter_map(|x| if let Value::Float(n)=x {Some(*n)} else {None}).collect()),
            "EnumArray" | "UIntArray" => Value::VecU32(out.iter().filter_map(|x| if let Value::UInt(n)=x {Some(*n)} else {None}).collect()),
            "Int64Array" => Value::Vec(out),
            "UInt64Array" => Value::VecU64(out.iter().filter_map(|x| if let Value::UInt64(n)=x {Some(*n)} else {None}).collect()),
            "Vector2Array" => Value::Vec(out),
            "Vector3Array" => Value::Vec(out),
            "String16Array" | "String32Array" | "String64Array" | "WString16Array" | "WString32Array" | "WString64Array" => Value::VecStr(out.iter().filter_map(|x| if let Value::Str(s)=x {Some(s.clone())} else {None}).collect()),
            _ => Value::Vec(out),
        };
        return Ok((v, off + 4 + count * size));
    }
    Ok((read_scalar(b, t, off)?, off + size))
}

pub fn parse_game_data(b: &[u8]) -> Result<GameDataFile, ParseError> {
    if b.len() < 0x28 { return Err(ParseError(format!("file too small ({} bytes)", b.len()))); }
    let magic = u32le(b, 0)?;
    if magic != MAGIC { return Err(ParseError(format!("not a GameData file (magic {})", hex32(magic)))); }
    let version = u32le(b, 4)?;
    let data_start = u32le(b, 8)? as usize;
    if data_start < 0x28 || data_start > b.len() || (data_start - 0x28) % 8 != 0 {
        return Err(ParseError(format!("bad data offset {} (file is {} bytes)", hex32(data_start as u32), b.len())));
    }
    let mut warnings = Vec::new();
    if version != 0x002d80eb {
        warnings.push(format!("Unknown format version {}; decoding may be wrong", hex32(version)));
    }

    #[derive(Clone)]
    struct Raw { hash: u32, type_name: String, value: u32 }
    let mut raw: Vec<Raw> = Vec::new();
    let mut type_id = 0usize;
    let mut o = 0x28;
    while o < data_start {
        let hash = u32le(b, o)?;
        let value = u32le(b, o + 4)?;
        if hash == 0 {
            type_id = value as usize;
            if type_id >= TYPE_NAMES.len() { return Err(ParseError(format!("unknown type id {} at {}", type_id, hex32(o as u32)))); }
            o += 8;
            continue;
        }
        raw.push(Raw { hash, type_name: TYPE_NAMES[type_id].to_string(), value });
        o += 8;
    }

    let mut entries = HashMap::new();
    let mut bool64 = HashSet::new();
    let mut expected_next = data_start;
    for r in &raw {
        if is_inline(&r.type_name) {
            entries.insert(r.hash, Entry { hash: r.hash, type_name: r.type_name.clone(), value: decode_inline(&r.type_name, r.value) });
            continue;
        }
        let off = r.value as usize;
        // Bool64bitKey with value 0 means "no keys".
        if r.type_name == "Bool64bitKey" && off == 0 { continue; }
        if off > b.len() { return Err(ParseError(format!("{} {} points past end", r.type_name, hex32(r.hash)))); }
        if off != expected_next {
            warnings.push(format!("{} {}: data at {}, expected {}", r.type_name, hex32(r.hash), hex32(off as u32), hex32(expected_next as u32)));
        }
        if r.type_name == "Bool64bitKey" {
            if (b.len() - off) % 8 != 0 { warnings.push("Bool64bitKey area not multiple of 8".into()); }
            let mut p = off;
            while p + 8 <= b.len() {
                let k = u64le(b, p)?;
                if k != 0 { bool64.insert(k); }
                p += 8;
            }
            expected_next = b.len();
            continue;
        }
        let (value, end) = decode_at(b, &r.type_name, off)?;
        entries.insert(r.hash, Entry { hash: r.hash, type_name: r.type_name.clone(), value });
        expected_next = end;
    }
    if expected_next != b.len() {
        warnings.push(format!("data area ends at {}, file is {} bytes", hex32(expected_next as u32), hex32(b.len() as u32)));
    }
    Ok(GameDataFile { version, entries, bool64, warnings })
}
