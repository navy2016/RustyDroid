//! `org.json` — `JSONObject`, `JSONArray`, `JSONTokener` and `JSONException`.
//!
//! Android ships org.json as part of the platform, so apps call it from DEX and
//! expect no dependency of their own. F-Droid parses its repository index,
//! mirrors and preferences with it, so the whole read side has to behave like
//! the platform class.
//!
//! Each host `JSONObject`/`JSONArray` owns a parsed document
//! (`serde_json::Value`) in [`Tables`]; nested objects handed to the app are
//! materialised as their own documents, so a mutation through
//! `getJSONObject("x")` affects that child only — org.json would write through
//! to the parent. Reads (what every F-Droid path does) are exact.
//!
//! Covered: `JSONObject(String)`, `JSONObject()`, `get*`/`opt*` for
//! String/int/long/double/boolean/JSONObject/JSONArray, `has`, `isNull`,
//! `keys`/`names`, `length`, `get`, `put` (all overloads), `remove`, `toString`,
//! `toString(int)`, `JSONObject.NULL`; `JSONArray(String)`, `JSONArray()`,
//! `length`, `get`/`opt`/`getString`… by index, `put` (all overloads),
//! `toString`, `join`; `JSONTokener` (`nextValue`, `nextString`, `next(char)`,
//! `more`, `back`, `toString`). Parsing is org.json-lenient where it matters for
//! stored preferences: single quotes, unquoted keys, trailing commas and
//! `;`/`=` separators are accepted by the preprocessing step below.

use std::collections::HashMap;

use crate::engine::Engine;
use crate::err::{Throwable, VmExit};
use crate::heap::ObjRef;
use crate::value::Value;

pub(crate) const JSON_OBJECT: &str = "Lorg/json/JSONObject;";
const JSON_ARRAY: &str = "Lorg/json/JSONArray;";
const JSON_TOKENER: &str = "Lorg/json/JSONTokener;";
const JSON_NULL: &str = "Lorg/json/JSONObject$Null;";
const JSON_EXCEPTION: &str = "Lorg/json/JSONException;";
const ITERATOR: &str = "Ljava/util/Iterator;";

/// Upper bound on sparse `JSONArray.put(index, value)` padding to prevent host OOM.
const MAX_JSON_ARRAY_INDEX: usize = 1_048_576;
/// Upper bound on nested `Map`/`Collection` conversion depth in `from_value`.
const MAX_CONVERT_DEPTH: usize = 64;

/// Parsed documents, keyed by the host object that owns them (ADR 024 tables).
#[derive(Debug, Default)]
pub(crate) struct Tables {
    pub(crate) docs: HashMap<ObjRef, serde_json::Value>,
    /// `JSONTokener` text, keyed by the tokener object.
    pub(crate) tokens: HashMap<ObjRef, (String, usize)>,
}

/// GC: keep only entries whose host object is still alive.
pub(crate) fn gc_purge(t: &mut Tables, alive: &dyn Fn(ObjRef) -> bool) {
    t.docs.retain(|k, _| alive(*k));
    t.tokens.retain(|k, _| alive(*k));
}

fn exc(msg: impl Into<String>) -> VmExit {
    VmExit::Exception(Throwable::new(JSON_EXCEPTION, msg))
}
fn jstr(vm: &mut Engine, s: impl Into<String>) -> Result<Value, VmExit> {
    Ok(Value::Obj(crate::intrinsics::alloc_string(vm, s.into())?))
}
fn sval(vm: &Engine, v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::Obj(r)) => vm.heap.as_str(*r).ok().map(str::to_string),
        _ => None,
    }
}
fn int_arg(args: &[Value], i: usize) -> i32 {
    args.get(i).and_then(|v| v.as_int().ok()).unwrap_or(0)
}
/// org.json accepts a few things strict JSON rejects; normalise them before
/// handing the text to `serde_json`.
fn lenient_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string: Option<char> = None;
    while let Some(c) = chars.next() {
        match in_string {
            Some(q) => {
                if c == '\\' {
                    if q != '\'' || chars.peek() != Some(&'\'') {
                        out.push(c);
                    }
                    if let Some(n) = chars.next() {
                        out.push(n);
                    }
                    continue;
                }
                if c == q {
                    out.push(if q == '\'' { '"' } else { c });
                    in_string = None;
                } else if c == '"' && q == '\'' {
                    out.push_str("\\\"");
                } else {
                    out.push(c);
                }
            }
            None => match c {
                '"' | '\'' => {
                    out.push('"');
                    in_string = Some(c);
                }
                ':' | '=' => {
                    // 只处理成员名，避免把值和数组元素变成字符串。
                    let end = out.trim_end().len();
                    let prefix = out[..end].trim_end_matches(|ch: char| {
                        ch.is_alphanumeric() || matches!(ch, '_' | '$' | '-' | '.')
                    });
                    let start = prefix.len();
                    let key = &out[start..end];
                    let name_start = |c: char| c.is_alphabetic() || matches!(c, '_' | '$');
                    if key.starts_with(name_start)
                        && prefix.trim_end().ends_with(['{', ','])
                        && !key.eq_ignore_ascii_case("true")
                        && !key.eq_ignore_ascii_case("false")
                        && !key.eq_ignore_ascii_case("null")
                        && !matches!(key, "NaN" | "Infinity")
                    {
                        out.insert(end, '"');
                        out.insert(start, '"');
                    }
                    out.push(':');
                }
                '}' | ']' => {
                    // 字符串里的 ",]" 和 ",}" 是内容，不能当成尾逗号。
                    if let Some(prefix) = out.trim_end().strip_suffix(',') {
                        out.truncate(prefix.len());
                    }
                    out.push(c);
                }
                '/' => {
                    // 注释是分隔符，直接删除会把相邻的键片段或数字拼成一个词。
                    match chars.peek() {
                        Some('/') => {
                            for n in chars.by_ref() {
                                if matches!(n, '\n' | '\r') {
                                    break;
                                }
                            }
                        }
                        Some('*') => {
                            chars.next();
                            let mut prev = '\0';
                            for n in chars.by_ref() {
                                if prev == '*' && n == '/' {
                                    break;
                                }
                                prev = n;
                            }
                        }
                        _ => {
                            out.push('/');
                            continue;
                        }
                    }
                    out.push(' ');
                }
                _ => out.push(c),
            },
        }
    }
    out
}

fn parse_doc(text: &str) -> Result<serde_json::Value, VmExit> {
    serde_json::from_str::<serde_json::Value>(text)
        .or_else(|_| serde_json::from_str::<serde_json::Value>(&lenient_json(text)))
        .map_err(|e| exc(format!("unexpected JSON input: {e}")))
}

fn doc_of(vm: &Engine, r: ObjRef) -> serde_json::Value {
    vm.fw
        .org_json
        .docs
        .get(&r)
        .cloned()
        .unwrap_or(serde_json::Value::Null)
}

fn set_doc(vm: &mut Engine, r: ObjRef, v: serde_json::Value) {
    vm.fw.org_json.docs.insert(r, v);
}

fn new_object(vm: &mut Engine, v: serde_json::Value) -> Result<Value, VmExit> {
    let r = vm
        .heap
        .alloc_instance(JSON_OBJECT.to_string(), Vec::new())
        .map_err(crate::err::oom_throwable)?;
    set_doc(vm, r, v);
    Ok(Value::Obj(r))
}

fn new_array(vm: &mut Engine, v: serde_json::Value) -> Result<Value, VmExit> {
    let r = vm
        .heap
        .alloc_instance(JSON_ARRAY.to_string(), Vec::new())
        .map_err(crate::err::oom_throwable)?;
    set_doc(vm, r, v);
    Ok(Value::Obj(r))
}

fn box_val(vm: &mut Engine, cls: &str, v: Value) -> Result<Value, VmExit> {
    Ok(Value::Obj(crate::boxes::box_value(vm, cls, v)?))
}

/// JSON → guest value (`Value::Obj` for nested documents and boxed primitives,
/// matching `org.json`'s `Object`-returning `get`/`opt`/`remove` contracts).
fn to_value(vm: &mut Engine, j: &serde_json::Value) -> Result<Value, VmExit> {
    Ok(match j {
        serde_json::Value::Null => null_value(vm)?,
        serde_json::Value::Bool(b) => Value::Obj(crate::boxes::boolean_obj(vm, *b)?),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if let Ok(small) = i32::try_from(i) {
                    box_val(vm, "Ljava/lang/Integer;", Value::Int(small))?
                } else {
                    box_val(vm, "Ljava/lang/Long;", Value::Long(i))?
                }
            } else {
                let d = n.as_f64().unwrap_or(0.0);
                box_val(vm, "Ljava/lang/Double;", Value::Double(d))?
            }
        }
        serde_json::Value::String(s) => jstr(vm, s.clone())?,
        serde_json::Value::Object(_) => new_object(vm, j.clone())?,
        serde_json::Value::Array(_) => new_array(vm, j.clone())?,
    })
}

fn number_from(_vm: &Engine, v: &Value) -> Option<serde_json::Number> {
    match v {
        Value::Int(i) => Some(serde_json::Number::from(*i)),
        Value::Long(l) => Some(serde_json::Number::from(*l)),
        Value::Float(f) => serde_json::Number::from_f64(f64::from(*f)),
        Value::Double(d) => serde_json::Number::from_f64(*d),
        // Strings are not numbers; neither are host documents.
        Value::Obj(_) => None,
        _ => None,
    }
}

/// guest value → JSON. `as_bool` distinguishes `put(name, int)` (number) from
/// `put(name, boolean)` (JSON boolean) — org.json's overloads differ there.
fn from_value(vm: &Engine, v: &Value, as_bool: bool) -> serde_json::Value {
    from_value_depth(vm, v, as_bool, 0)
}

fn from_value_depth(vm: &Engine, v: &Value, as_bool: bool, depth: usize) -> serde_json::Value {
    match v {
        Value::Null => serde_json::Value::Null,
        Value::Obj(r) => {
            if let Ok(s) = vm.heap.as_str(*r) {
                return serde_json::Value::String(s.to_string());
            }
            let cls = vm.heap.class_of(*r).ok();
            if cls == Some(JSON_NULL) {
                return serde_json::Value::Null;
            }
            if let Some(d) = vm.fw.org_json.docs.get(r) {
                return d.clone();
            }
            match cls {
                Some("Ljava/lang/Boolean;") => {
                    let field = vm.heap.get_field(*r, "value");
                    let on = matches!(field, Ok(Value::Int(i)) if i != 0);
                    return serde_json::Value::Bool(on);
                }
                Some("Ljava/lang/Byte;" | "Ljava/lang/Short;" | "Ljava/lang/Integer;") => {
                    if let Ok(Value::Int(i)) = vm.heap.get_field(*r, "value") {
                        return serde_json::Value::Number(serde_json::Number::from(i));
                    }
                }
                Some("Ljava/lang/Long;") => {
                    if let Ok(Value::Long(l)) = vm.heap.get_field(*r, "value") {
                        return serde_json::Value::Number(serde_json::Number::from(l));
                    }
                }
                Some("Ljava/lang/Float;") => {
                    if let Ok(Value::Float(f)) = vm.heap.get_field(*r, "value") {
                        if let Some(n) = serde_json::Number::from_f64(f64::from(f)) {
                            return serde_json::Value::Number(n);
                        }
                        return serde_json::Value::Null;
                    }
                }
                Some("Ljava/lang/Double;") => {
                    if let Ok(Value::Double(d)) = vm.heap.get_field(*r, "value") {
                        if let Some(n) = serde_json::Number::from_f64(d) {
                            return serde_json::Value::Number(n);
                        }
                        return serde_json::Value::Null;
                    }
                }
                Some("Ljava/lang/Character;") => {
                    if let Ok(Value::Int(c)) = vm.heap.get_field(*r, "value") {
                        let s = String::from_utf16_lossy(&[c as u16]);
                        return serde_json::Value::String(s);
                    }
                }
                _ => {}
            }
            if depth < MAX_CONVERT_DEPTH {
                match vm.fw.objects.get(r) {
                    Some(crate::framework::HostObj::Map { entries }) => {
                        let mut map = serde_json::Map::new();
                        for (k, val) in entries {
                            if let Value::Obj(ko) = k {
                                let raw = vm.heap.as_str(*ko).unwrap_or_default();
                                let key = raw.to_string();
                                map.insert(key, from_value_depth(vm, val, false, depth + 1));
                            }
                        }
                        return serde_json::Value::Object(map);
                    }
                    Some(crate::framework::HostObj::List { elems }) => {
                        let items = elems
                            .iter()
                            .map(|el| from_value_depth(vm, el, false, depth + 1))
                            .collect();
                        return serde_json::Value::Array(items);
                    }
                    _ => {}
                }
            }
            serde_json::Value::String(String::new())
        }
        Value::Int(i) => {
            if as_bool {
                serde_json::Value::Bool(*i != 0)
            } else if let Some(n) = number_from(vm, v) {
                serde_json::Value::Number(n)
            } else {
                serde_json::Value::Null
            }
        }
        Value::Long(_) | Value::Float(_) | Value::Double(_) => match number_from(vm, v) {
            Some(n) => serde_json::Value::Number(n),
            None => serde_json::Value::Null,
        },
        // Internal interpreter encodings never reach a JSON document.
        _ => serde_json::Value::Null,
    }
}

fn as_string(j: &serde_json::Value) -> String {
    match j {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn as_int(j: &serde_json::Value) -> Result<i32, VmExit> {
    match j {
        serde_json::Value::Number(n) => n
            .as_i64()
            .map(|v| v as i32)
            .or_else(|| n.as_f64().map(|f| f as i32))
            .ok_or_else(|| exc("Not a number")),
        serde_json::Value::String(s) => s
            .trim()
            .parse::<f64>()
            .map(|f| f as i32)
            .map_err(|_| exc(format!("For input string: \"{s}\""))),
        serde_json::Value::Bool(b) => Ok(i32::from(*b)),
        _ => Err(exc("Not a number")),
    }
}

fn as_long(j: &serde_json::Value) -> Result<i64, VmExit> {
    match j {
        serde_json::Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .ok_or_else(|| exc("Not a number")),
        serde_json::Value::String(s) => s
            .trim()
            .parse::<f64>()
            .map(|f| f as i64)
            .map_err(|_| exc(format!("For input string: \"{s}\""))),
        serde_json::Value::Bool(b) => Ok(i64::from(*b)),
        _ => Err(exc("Not a number")),
    }
}

fn as_double(j: &serde_json::Value) -> Result<f64, VmExit> {
    match j {
        serde_json::Value::Number(n) => n.as_f64().ok_or_else(|| exc("Not a number")),
        serde_json::Value::String(s) => s
            .trim()
            .parse::<f64>()
            .map_err(|_| exc(format!("For input string: \"{s}\""))),
        serde_json::Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        _ => Err(exc("Not a number")),
    }
}

fn as_boolean(j: &serde_json::Value) -> Result<bool, VmExit> {
    match j {
        serde_json::Value::Bool(b) => Ok(*b),
        serde_json::Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(exc(format!("\"{s}\" is not a boolean."))),
        },
        serde_json::Value::Number(n) => Ok(n.as_f64().map(|f| f != 0.0).unwrap_or(false)),
        serde_json::Value::Null => Err(exc("JSONObject[\"\"] is not a boolean.")),
        _ => Err(exc("not a boolean")),
    }
}

// ---------------------------------------------------------------------------
// JSONObject
// ---------------------------------------------------------------------------

/// Classes passed through unchanged by `JSONObject.wrap(Object)`.
const WRAP_PASSTHROUGH: &[&str] = &[
    JSON_OBJECT,
    JSON_ARRAY,
    JSON_NULL,
    "Ljava/lang/String;",
    "Ljava/lang/Boolean;",
    "Ljava/lang/Byte;",
    "Ljava/lang/Character;",
    "Ljava/lang/Short;",
    "Ljava/lang/Integer;",
    "Ljava/lang/Long;",
    "Ljava/lang/Float;",
    "Ljava/lang/Double;",
];

fn object_static(vm: &mut Engine, name: &str, args: &[Value]) -> Result<Option<Value>, VmExit> {
    Ok(Some(match name {
        "numberToString" => {
            let s = match args.first() {
                Some(Value::Double(d)) => format!("{d}"),
                Some(Value::Float(f)) => format!("{f}"),
                Some(Value::Long(l)) => l.to_string(),
                Some(Value::Int(i)) => i.to_string(),
                _ => "0".to_string(),
            };
            jstr(vm, s)?
        }
        "quote" => {
            let s = sval(vm, args.first()).unwrap_or_default();
            jstr(vm, serde_json::Value::String(s).to_string())?
        }
        "wrap" => {
            let inner = args.first().cloned().unwrap_or(Value::Null);
            match inner {
                Value::Null => null_value(vm)?,
                Value::Obj(r) => {
                    let cls = vm.heap.class_of(r).ok();
                    let keep = cls.is_some_and(|c| WRAP_PASSTHROUGH.contains(&c));
                    if keep {
                        Value::Obj(r)
                    } else {
                        match from_value(vm, &Value::Obj(r), false) {
                            v @ serde_json::Value::Object(_) => new_object(vm, v)?,
                            v @ serde_json::Value::Array(_) => new_array(vm, v)?,
                            other => to_value(vm, &other)?,
                        }
                    }
                }
                other => {
                    let val = from_value(vm, &other, false);
                    to_value(vm, &val)?
                }
            }
        }
        _ => return Ok(None),
    }))
}

/// Canonical `JSONObject.NULL` singleton, cached in `vm.statics`.
pub(crate) fn null_value(vm: &mut Engine) -> Result<Value, VmExit> {
    let key = (JSON_OBJECT.to_string(), "NULL".to_string());
    if let Some(v) = vm.statics.get(&key).cloned() {
        return Ok(v);
    }
    let r = vm
        .heap
        .alloc_instance(JSON_NULL.to_string(), Vec::new())
        .map_err(crate::err::oom_throwable)?;
    vm.statics.insert(key, Value::Obj(r));
    Ok(Value::Obj(r))
}

/// `JSONObject.NULL`: a sentinel whose `toString` is `"null"`.
pub(crate) fn host_static(
    vm: &mut Engine,
    owner: &str,
    field: &str,
) -> Result<Option<Value>, VmExit> {
    if owner != JSON_OBJECT || field != "NULL" {
        return Ok(None);
    }
    Ok(Some(null_value(vm)?))
}

fn object_instance(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    // ---- constructors -----------------------------------------------------
    if name == "<init>" {
        let doc = if sig.starts_with("(Ljava/util/Map;)") {
            match args.first() {
                Some(v @ Value::Obj(_)) => match from_value(vm, v, false) {
                    obj @ serde_json::Value::Object(_) => obj,
                    _ => serde_json::Value::Object(serde_json::Map::new()),
                },
                _ => serde_json::Value::Object(serde_json::Map::new()),
            }
        } else if sig.starts_with("(Lorg/json/JSONTokener;)") {
            let Some(Value::Obj(tok)) = args.first() else {
                return Err(exc("JSONTokener is null"));
            };
            match tokener_next_json(vm, *tok) {
                Some(obj @ serde_json::Value::Object(_)) => obj,
                _ => return Err(exc("Value from JSONTokener is not a JSONObject")),
            }
        } else {
            match args.first() {
                Some(Value::Obj(_)) => {
                    let text = sval(vm, args.first()).unwrap_or_default();
                    match parse_doc(&text)? {
                        obj @ serde_json::Value::Object(_) => obj,
                        _ => return Err(exc("Value cannot be converted to JSONObject")),
                    }
                }
                _ => serde_json::Value::Object(serde_json::Map::new()),
            }
        };
        set_doc(vm, recv, doc);
        return Ok(Some(Value::Null));
    }

    let doc = doc_of(vm, recv);
    let is_object = doc.is_object();
    let mut obj = if is_object {
        doc.as_object().cloned().unwrap_or_default()
    } else {
        serde_json::Map::new()
    };

    // Index-based methods only exist on JSONArray, but `get(int)` on an object
    // is a programming error in org.json too: not found here.
    Ok(Some(match name {
        "getString" | "optString" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            match obj.get(&key) {
                Some(v) if name == "getString" || !v.is_null() => jstr(vm, as_string(v))?,
                _ if name == "optString" && args.len() >= 2 => args[1].clone(),
                _ if name == "optString" => jstr(vm, "")?,
                _ => return Err(exc(format!("No value for {key}"))),
            }
        }
        "getInt" | "optInt" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            if name == "optInt" {
                Value::Int(
                    obj.get(&key)
                        .filter(|v| !v.is_null())
                        .and_then(|v| as_int(v).ok())
                        .unwrap_or_else(|| int_arg(args, 1)),
                )
            } else {
                match obj.get(&key) {
                    Some(v) if !v.is_null() => Value::Int(as_int(v)?),
                    _ => return Err(exc(format!("No value for {key}"))),
                }
            }
        }
        "getLong" | "optLong" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            if name == "optLong" {
                let fallback = args
                    .get(1)
                    .and_then(|v| match v {
                        Value::Long(l) => Some(*l),
                        Value::Int(i) => Some(i64::from(*i)),
                        _ => None,
                    })
                    .unwrap_or(0);
                Value::Long(
                    obj.get(&key)
                        .filter(|v| !v.is_null())
                        .and_then(|v| as_long(v).ok())
                        .unwrap_or(fallback),
                )
            } else {
                match obj.get(&key) {
                    Some(v) if !v.is_null() => Value::Long(as_long(v)?),
                    _ => return Err(exc(format!("No value for {key}"))),
                }
            }
        }
        "getDouble" | "optDouble" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            if name == "optDouble" {
                let fallback = match args.get(1) {
                    Some(Value::Double(d)) => *d,
                    Some(Value::Int(i)) => f64::from(*i),
                    _ => f64::NAN,
                };
                Value::Double(
                    obj.get(&key)
                        .filter(|v| !v.is_null())
                        .and_then(|v| as_double(v).ok())
                        .unwrap_or(fallback),
                )
            } else {
                match obj.get(&key) {
                    Some(v) if !v.is_null() => Value::Double(as_double(v)?),
                    _ => return Err(exc(format!("No value for {key}"))),
                }
            }
        }
        "getBoolean" | "optBoolean" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            if name == "optBoolean" {
                Value::Int(
                    obj.get(&key)
                        .filter(|v| !v.is_null())
                        .and_then(|v| as_boolean(v).ok())
                        .map(i32::from)
                        .unwrap_or_else(|| int_arg(args, 1)),
                )
            } else {
                match obj.get(&key) {
                    Some(v) if !v.is_null() => Value::Int(i32::from(as_boolean(v)?)),
                    _ => return Err(exc(format!("No value for {key}"))),
                }
            }
        }
        "get" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            match obj.get(&key) {
                Some(v) => to_value(vm, v)?,
                None => return Err(exc(format!("No value for {key}"))),
            }
        }
        "opt" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            match obj.get(&key) {
                Some(v) => to_value(vm, v)?,
                None => Value::Null,
            }
        }
        "getJSONObject" | "optJSONObject" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            match obj.get(&key) {
                Some(serde_json::Value::Object(o)) => {
                    new_object(vm, serde_json::Value::Object(o.clone()))?
                }
                _ if name == "optJSONObject" => Value::Null,
                Some(_) => return Err(exc(format!("Value {key} is not a JSONObject."))),
                None => return Err(exc(format!("No value for {key}"))),
            }
        }
        "getJSONArray" | "optJSONArray" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            match obj.get(&key) {
                Some(serde_json::Value::Array(a)) => {
                    new_array(vm, serde_json::Value::Array(a.clone()))?
                }
                _ if name == "optJSONArray" => Value::Null,
                Some(_) => return Err(exc(format!("Value {key} is not a JSONArray."))),
                None => return Err(exc(format!("No value for {key}"))),
            }
        }
        "has" => Value::Int(i32::from(
            obj.contains_key(&sval(vm, args.first()).unwrap_or_default()),
        )),
        "isNull" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            Value::Int(i32::from(matches!(
                obj.get(&key),
                Some(serde_json::Value::Null) | None
            )))
        }
        "length" => Value::Int(obj.len() as i32),
        "keys" | "names" => {
            let names: Vec<String> = obj.keys().cloned().collect();
            if name == "names" {
                if names.is_empty() {
                    Value::Null
                } else {
                    let arr: Vec<serde_json::Value> =
                        names.into_iter().map(serde_json::Value::String).collect();
                    new_array(vm, serde_json::Value::Array(arr))?
                }
            } else {
                let mut elems = Vec::with_capacity(names.len());
                for n in &names {
                    elems.push(jstr(vm, n.clone())?);
                }
                let it = vm
                    .heap
                    .alloc_instance(ITERATOR.to_string(), Vec::new())
                    .map_err(crate::err::oom_throwable)?;
                vm.fw
                    .objects
                    .insert(it, crate::framework::HostObj::Iter { elems, pos: 0 });
                Value::Obj(it)
            }
        }
        "put" | "putOpt" => {
            let key = match args.first() {
                None | Some(Value::Null) => {
                    if name == "putOpt" {
                        return Ok(Some(Value::Obj(recv)));
                    }
                    return Err(exc("Names must be non-null"));
                }
                Some(v) => {
                    let fallback = || as_string(&from_value(vm, v, false));
                    sval(vm, Some(v)).unwrap_or_else(fallback)
                }
            };
            let is_obj_overload = sig.starts_with("(Ljava/lang/String;Ljava/lang/Object;)");
            if is_obj_overload && matches!(args.get(1), None | Some(Value::Null)) {
                if name == "put" {
                    obj.remove(&key);
                    set_doc(vm, recv, serde_json::Value::Object(obj));
                }
                return Ok(Some(Value::Obj(recv)));
            }
            let as_bool = sig.starts_with("(Ljava/lang/String;Z)");
            let j = match args.get(1) {
                Some(v) => from_value(vm, v, as_bool),
                None => serde_json::Value::Null,
            };
            obj.insert(key, j);
            set_doc(vm, recv, serde_json::Value::Object(obj));
            Value::Obj(recv)
        }
        "accumulate" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            let j = from_value(vm, args.get(1).unwrap_or(&Value::Null), false);
            let entry = obj
                .entry(key)
                .or_insert_with(|| serde_json::Value::Array(Vec::new()));
            match entry {
                serde_json::Value::Array(a) => a.push(j),
                other => {
                    let prev = other.clone();
                    *other = serde_json::Value::Array(vec![prev, j]);
                }
            }
            set_doc(vm, recv, serde_json::Value::Object(obj));
            Value::Obj(recv)
        }
        "remove" => {
            let key = sval(vm, args.first()).unwrap_or_default();
            let removed = obj.remove(&key);
            set_doc(vm, recv, serde_json::Value::Object(obj));
            match removed {
                Some(v) => to_value(vm, &v)?,
                None => Value::Null,
            }
        }
        "toString" => {
            let text = if args.is_empty() {
                serde_json::Value::Object(obj).to_string()
            } else {
                serde_json::to_string_pretty(&serde_json::Value::Object(obj))
                    .unwrap_or_else(|_| "{}".to_string())
            };
            jstr(vm, text)?
        }
        "equals" => {
            let other = args.first().and_then(|v| match v {
                Value::Obj(o) => vm.fw.org_json.docs.get(o).cloned(),
                _ => None,
            });
            let self_doc = serde_json::Value::Object(obj);
            Value::Int(i32::from(other.as_ref() == Some(&self_doc)))
        }
        "hashCode" => {
            let self_doc = serde_json::Value::Object(obj);
            Value::Int(self_doc.to_string().len() as i32)
        }
        "keySet" => {
            let names: Vec<String> = obj.keys().cloned().collect();
            let r = vm
                .heap
                .alloc_instance("Ljava/util/LinkedHashSet;".to_string(), Vec::new())
                .map_err(crate::err::oom_throwable)?;
            let mut elems = Vec::with_capacity(names.len());
            for n in names {
                elems.push(jstr(vm, n)?);
            }
            vm.fw
                .objects
                .insert(r, crate::framework::HostObj::List { elems });
            Value::Obj(r)
        }
        "toMap" | "toList" => return Ok(None),
        _ => return Ok(None),
    }))
}

fn null_instance(
    vm: &mut Engine,
    name: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let _ = recv;
    Ok(Some(match name {
        "toString" => jstr(vm, "null")?,
        "equals" => Value::Int(i32::from(match args.first() {
            None | Some(Value::Null) => true,
            Some(Value::Obj(o)) => vm.heap.class_of(*o).ok() == Some(JSON_NULL),
            _ => false,
        })),
        "hashCode" => Value::Int(0),
        _ => return Ok(None),
    }))
}

// ---------------------------------------------------------------------------
// JSONArray
// ---------------------------------------------------------------------------

fn get_opt(a: &[serde_json::Value], i: i32) -> Option<&serde_json::Value> {
    usize::try_from(i).ok().and_then(|u| a.get(u))
}

fn array_instance(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if name == "<init>" {
        let doc = if sig.starts_with("(Ljava/util/Collection;)") {
            match args.first() {
                Some(v @ Value::Obj(_)) => match from_value(vm, v, false) {
                    arr @ serde_json::Value::Array(_) => arr,
                    _ => serde_json::Value::Array(Vec::new()),
                },
                _ => serde_json::Value::Array(Vec::new()),
            }
        } else if sig.starts_with("(Lorg/json/JSONTokener;)") {
            let Some(Value::Obj(tok)) = args.first() else {
                return Err(exc("JSONTokener is null"));
            };
            match tokener_next_json(vm, *tok) {
                Some(arr @ serde_json::Value::Array(_)) => arr,
                _ => return Err(exc("Value from JSONTokener is not a JSONArray")),
            }
        } else {
            match args.first() {
                Some(Value::Obj(_)) => {
                    let text = sval(vm, args.first()).unwrap_or_default();
                    match parse_doc(&text)? {
                        v @ serde_json::Value::Array(_) => v,
                        _ => return Err(exc("Value cannot be converted to JSONArray")),
                    }
                }
                _ => serde_json::Value::Array(Vec::new()),
            }
        };
        set_doc(vm, recv, doc);
        return Ok(Some(Value::Null));
    }

    let doc = doc_of(vm, recv);
    let mut arr = match doc {
        serde_json::Value::Array(a) => a,
        _ => Vec::new(),
    };
    let idx = int_arg(args, 0);
    let check = |i: i32, len: usize| -> Result<usize, VmExit> {
        if i < 0 || i as usize >= len {
            Err(exc(format!("Index {i} out of range [0..{len})")))
        } else {
            Ok(i as usize)
        }
    };

    Ok(Some(match name {
        "length" => Value::Int(arr.len() as i32),
        "getString" | "optString" => {
            if name == "optString" {
                match get_opt(&arr, idx).filter(|v| !v.is_null()) {
                    Some(v) => jstr(vm, as_string(v))?,
                    None if args.len() >= 2 => args[1].clone(),
                    None => jstr(vm, "")?,
                }
            } else {
                let i = check(idx, arr.len())?;
                jstr(vm, as_string(&arr[i]))?
            }
        }
        "getInt" | "optInt" => {
            if name == "optInt" {
                Value::Int(
                    get_opt(&arr, idx)
                        .filter(|v| !v.is_null())
                        .and_then(|v| as_int(v).ok())
                        .unwrap_or_else(|| int_arg(args, 1)),
                )
            } else {
                Value::Int(as_int(&arr[check(idx, arr.len())?])?)
            }
        }
        "getLong" | "optLong" => {
            if name == "optLong" {
                let fallback = args
                    .get(1)
                    .and_then(|v| match v {
                        Value::Long(l) => Some(*l),
                        Value::Int(i) => Some(i64::from(*i)),
                        _ => None,
                    })
                    .unwrap_or(0);
                Value::Long(
                    get_opt(&arr, idx)
                        .filter(|v| !v.is_null())
                        .and_then(|v| as_long(v).ok())
                        .unwrap_or(fallback),
                )
            } else {
                Value::Long(as_long(&arr[check(idx, arr.len())?])?)
            }
        }
        "getDouble" | "optDouble" => {
            if name == "optDouble" {
                let fallback = match args.get(1) {
                    Some(Value::Double(d)) => *d,
                    Some(Value::Int(i)) => f64::from(*i),
                    _ => f64::NAN,
                };
                Value::Double(
                    get_opt(&arr, idx)
                        .filter(|v| !v.is_null())
                        .and_then(|v| as_double(v).ok())
                        .unwrap_or(fallback),
                )
            } else {
                Value::Double(as_double(&arr[check(idx, arr.len())?])?)
            }
        }
        "getBoolean" | "optBoolean" => {
            if name == "optBoolean" {
                Value::Int(
                    get_opt(&arr, idx)
                        .filter(|v| !v.is_null())
                        .and_then(|v| as_boolean(v).ok())
                        .map(i32::from)
                        .unwrap_or_else(|| int_arg(args, 1)),
                )
            } else {
                Value::Int(i32::from(as_boolean(&arr[check(idx, arr.len())?])?))
            }
        }
        "get" => {
            let i = check(idx, arr.len())?;
            to_value(vm, &arr[i])?
        }
        "opt" => match get_opt(&arr, idx) {
            Some(v) => to_value(vm, v)?,
            None => Value::Null,
        },
        "getJSONObject" | "optJSONObject" => {
            if name == "optJSONObject" {
                match get_opt(&arr, idx) {
                    Some(serde_json::Value::Object(o)) => {
                        new_object(vm, serde_json::Value::Object(o.clone()))?
                    }
                    _ => Value::Null,
                }
            } else {
                match &arr[check(idx, arr.len())?] {
                    serde_json::Value::Object(o) => {
                        new_object(vm, serde_json::Value::Object(o.clone()))?
                    }
                    _ => return Err(exc(format!("Value at {idx} is not a JSONObject."))),
                }
            }
        }
        "getJSONArray" | "optJSONArray" => {
            if name == "optJSONArray" {
                match get_opt(&arr, idx) {
                    Some(serde_json::Value::Array(a)) => {
                        new_array(vm, serde_json::Value::Array(a.clone()))?
                    }
                    _ => Value::Null,
                }
            } else {
                match &arr[check(idx, arr.len())?] {
                    serde_json::Value::Array(a) => {
                        new_array(vm, serde_json::Value::Array(a.clone()))?
                    }
                    _ => return Err(exc(format!("Value at {idx} is not a JSONArray."))),
                }
            }
        }
        "put" => {
            // `put(int index, <T> value)` vs `put(<T> value)`.
            let indexed = args.len() == 2 && sig.starts_with("(I");
            let as_bool = sig.starts_with("(Z)") || sig.starts_with("(IZ)");
            let (at, v) = if indexed {
                (
                    Some(int_arg(args, 0)),
                    args.get(1).cloned().unwrap_or(Value::Null),
                )
            } else {
                (None, args.first().cloned().unwrap_or(Value::Null))
            };
            let j = from_value(vm, &v, as_bool);
            match at {
                Some(i) if i < 0 => return Err(exc(format!("JSONArray[{i}] not found."))),
                Some(i) => {
                    let u = i as usize;
                    if u > MAX_JSON_ARRAY_INDEX {
                        return Err(exc(format!(
                            "JSONArray index {u} exceeds maximum ({MAX_JSON_ARRAY_INDEX})"
                        )));
                    }
                    if u >= arr.len() {
                        arr.resize(u + 1, serde_json::Value::Null);
                    }
                    arr[u] = j;
                }
                None => arr.push(j),
            }
            set_doc(vm, recv, serde_json::Value::Array(arr));
            Value::Obj(recv)
        }
        "isNull" => Value::Int(i32::from(matches!(
            get_opt(&arr, idx),
            None | Some(serde_json::Value::Null)
        ))),
        "remove" => {
            if args.is_empty() {
                set_doc(vm, recv, serde_json::Value::Array(Vec::new()));
                Value::Null
            } else if idx >= 0 && (idx as usize) < arr.len() {
                let v = arr.remove(idx as usize);
                set_doc(vm, recv, serde_json::Value::Array(arr));
                to_value(vm, &v)?
            } else {
                Value::Null
            }
        }
        "toString" => {
            let text = if args.is_empty() {
                serde_json::Value::Array(arr).to_string()
            } else {
                serde_json::to_string_pretty(&serde_json::Value::Array(arr))
                    .unwrap_or_else(|_| "[]".to_string())
            };
            jstr(vm, text)?
        }
        "join" => {
            let sep = sval(vm, args.first()).unwrap_or_else(|| ",".to_string());
            let parts: Vec<String> = arr
                .iter()
                .map(|v| match v {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .collect();
            jstr(vm, parts.join(&sep))?
        }
        "equals" => {
            let other = args.first().and_then(|v| match v {
                Value::Obj(o) => vm.fw.org_json.docs.get(o).cloned(),
                _ => None,
            });
            let self_doc = serde_json::Value::Array(arr);
            Value::Int(i32::from(other.as_ref() == Some(&self_doc)))
        }
        "hashCode" => Value::Int(arr.len() as i32),
        "iterator" | "toList" => return Ok(None),
        _ => return Ok(None),
    }))
}

// ---------------------------------------------------------------------------
// JSONTokener
// ---------------------------------------------------------------------------

fn tokener_next_json(vm: &mut Engine, tok: ObjRef) -> Option<serde_json::Value> {
    let (text, mut pos) = vm.fw.org_json.tokens.get(&tok).cloned()?;
    let chars: Vec<char> = text.chars().collect();
    while pos < chars.len() && chars[pos].is_whitespace() {
        pos += 1;
    }
    let rest: String = chars[pos..].iter().collect();
    let de = serde_json::Deserializer::from_str(&rest);
    let mut stream = de.into_iter::<serde_json::Value>();
    let val = stream.next()?.ok()?;
    let used = stream.byte_offset();
    // Byte offset → char offset.
    let consumed = rest
        .char_indices()
        .take_while(|(i, _)| *i < used)
        .count()
        .max(1);
    vm.fw.org_json.tokens.insert(tok, (text, pos + consumed));
    Some(val)
}

fn tokener_instance(
    vm: &mut Engine,
    name: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if name == "<init>" {
        let text = sval(vm, args.first()).unwrap_or_default();
        vm.fw.org_json.tokens.insert(recv, (text, 0));
        return Ok(Some(Value::Null));
    }
    let Some((text, mut pos)) = vm.fw.org_json.tokens.get(&recv).cloned() else {
        return Ok(None);
    };
    let chars: Vec<char> = text.chars().collect();
    let skip_ws = |p: &mut usize| {
        while *p < chars.len() && chars[*p].is_whitespace() {
            *p += 1;
        }
    };
    Ok(Some(match name {
        "more" => {
            skip_ws(&mut pos);
            vm.fw.org_json.tokens.insert(recv, (text.clone(), pos));
            Value::Int(i32::from(pos < chars.len()))
        }
        "next" => {
            skip_ws(&mut pos);
            let c = chars.get(pos).copied().unwrap_or('\0');
            pos += 1;
            vm.fw.org_json.tokens.insert(recv, (text.clone(), pos));
            Value::Int(u32::from(c) as i32)
        }
        "back" => {
            pos = pos.saturating_sub(1);
            vm.fw.org_json.tokens.insert(recv, (text.clone(), pos));
            Value::Null
        }
        "nextString" => {
            skip_ws(&mut pos);
            let quote = chars.get(pos).copied().unwrap_or('"');
            pos += 1;
            let mut out = String::new();
            while pos < chars.len() {
                let c = chars[pos];
                pos += 1;
                if c == quote {
                    break;
                }
                if c == '\\' && pos < chars.len() {
                    let e = chars[pos];
                    pos += 1;
                    out.push(match e {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        'b' => '\u{8}',
                        'f' => '\u{c}',
                        other => other,
                    });
                    continue;
                }
                out.push(c);
            }
            vm.fw.org_json.tokens.insert(recv, (text.clone(), pos));
            jstr(vm, out)?
        }
        "nextValue" => match tokener_next_json(vm, recv) {
            Some(v) => to_value(vm, &v)?,
            None => Value::Null,
        },
        "toString" => jstr(vm, text.clone())?,
        _ => return Ok(None),
    }))
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

pub(crate) fn static_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    _sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match class {
        JSON_OBJECT => object_static(vm, name, args),
        _ => Ok(None),
    }
}

pub(crate) fn instance_intrinsic(
    vm: &mut Engine,
    recv_class: &str,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match recv_class {
        JSON_OBJECT => object_instance(vm, name, sig, recv, args),
        JSON_ARRAY => array_instance(vm, name, sig, recv, args),
        JSON_TOKENER => tokener_instance(vm, name, recv, args),
        JSON_NULL => null_instance(vm, name, recv, args),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VmConfig;

    fn alloc_obj(vm: &mut Engine, class: &str) -> ObjRef {
        let r = vm.heap.alloc_instance(class.to_string(), Vec::new());
        r.expect("alloc")
    }

    fn str_val(vm: &mut Engine, s: &str) -> Value {
        jstr(vm, s).expect("jstr")
    }

    fn as_rust_str(vm: &Engine, v: Value) -> String {
        match v {
            Value::Obj(r) => {
                let s = vm.heap.as_str(r).expect("string");
                s.to_string()
            }
            other => panic!("expected string, got {other:?}"),
        }
    }

    fn call(vm: &mut Engine, obj: ObjRef, name: &str, sig: &str, args: &[Value]) -> Value {
        vm.invoke_instance(obj, name, sig, args).unwrap()
    }

    #[test]
    fn json_object_preserves_zero_false_and_null_sentinel_and_removes_java_null() {
        let mut vm = Engine::new(Vec::new(), VmConfig::default());
        let obj = alloc_obj(&mut vm, JSON_OBJECT);
        call(&mut vm, obj, "<init>", "()V", &[]);

        let k_count = str_val(&mut vm, "count");
        let put_i = "(Ljava/lang/String;I)Lorg/json/JSONObject;";
        call(
            &mut vm,
            obj,
            "put",
            put_i,
            &[k_count.clone(), Value::Int(0)],
        );
        let has_s = "(Ljava/lang/String;)Z";
        let k_count_arg = std::slice::from_ref(&k_count);
        let has_count = call(&mut vm, obj, "has", has_s, k_count_arg);
        assert_eq!(has_count, Value::Int(1));
        let get_i = "(Ljava/lang/String;)I";
        let got_count = call(&mut vm, obj, "getInt", get_i, &[k_count]);
        assert_eq!(got_count, Value::Int(0));

        let k_flag = str_val(&mut vm, "flag");
        let put_z = "(Ljava/lang/String;Z)Lorg/json/JSONObject;";
        call(&mut vm, obj, "put", put_z, &[k_flag.clone(), Value::Int(0)]);
        let got_flag = call(&mut vm, obj, "getBoolean", has_s, &[k_flag]);
        assert_eq!(got_flag, Value::Int(0));

        let null_sentinel = null_value(&mut vm).unwrap();
        let got_null = host_static(&mut vm, JSON_OBJECT, "NULL").unwrap();
        assert_eq!(got_null, Some(null_sentinel.clone()));
        let k_null = str_val(&mut vm, "n");
        let put_o = "(Ljava/lang/String;Ljava/lang/Object;)Lorg/json/JSONObject;";
        call(&mut vm, obj, "put", put_o, &[k_null.clone(), null_sentinel]);
        let k_null_arg = std::slice::from_ref(&k_null);
        let has_null = call(&mut vm, obj, "has", has_s, k_null_arg);
        assert_eq!(has_null, Value::Int(1));
        let is_null = call(&mut vm, obj, "isNull", has_s, k_null_arg);
        assert_eq!(is_null, Value::Int(1));

        // Java null removes the key.
        call(&mut vm, obj, "put", put_o, &[k_null.clone(), Value::Null]);
        let has_after = call(&mut vm, obj, "has", has_s, &[k_null]);
        assert_eq!(has_after, Value::Int(0));

        let raw_json = call(&mut vm, obj, "toString", "()Ljava/lang/String;", &[]);
        let serialized = as_rust_str(&vm, raw_json);
        assert!(serialized.contains("\"count\":0"), "got {serialized}");
        assert!(serialized.contains("\"flag\":false"), "got {serialized}");
    }

    #[test]
    fn json_array_accepts_unquoted_keys_in_nested_objects() {
        let mut vm = Engine::new(Vec::new(), VmConfig::default());
        let arr = alloc_obj(&mut vm, JSON_ARRAY);
        let text = "[['ESC',{key: 'DRAWER', popup: 'PASTE'}],['TAB']]";
        let src = str_val(&mut vm, text);
        call(&mut vm, arr, "<init>", "(Ljava/lang/String;)V", &[src]);
        assert_eq!(
            doc_of(&vm, arr),
            serde_json::json!([["ESC", {"key": "DRAWER", "popup": "PASTE"}], ["TAB"]])
        );
    }

    #[test]
    fn lenient_keys_preserve_literals_and_quoted_punctuation() {
        let input = r#"{ /* name */ foo-bar = [true, false, null, 3],
                        标签 /* value */ : 'x,] {key: "y",}',
                        child: {id_2: 4, label: 'can\'t',}, }"#;
        let parsed = parse_doc(input).unwrap();
        assert_eq!(parsed["foo-bar"], serde_json::json!([true, false, null, 3]));
        assert_eq!(parsed["标签"], r#"x,] {key: "y",}"#);
        assert_eq!(parsed["child"]["id_2"], 4);
        assert_eq!(parsed["child"]["label"], "can't");
    }

    #[test]
    fn lenient_keys_reject_invalid_tokens() {
        for invalid in [
            "{key:}",
            "{key: bare}",
            "[0,bare]",
            "{true:1}",
            "{1:2}",
            "{NaN:1}",
            "{key/* gap */more:1}",
            "{key:1// gap\n2}",
        ] {
            let error = parse_doc(invalid).unwrap_err();
            assert!(matches!(error, VmExit::Exception(t) if t.class == JSON_EXCEPTION));
        }
    }

    #[test]
    fn json_array_zero_bounds_and_deep_nesting_guards() {
        let mut vm = Engine::new(Vec::new(), VmConfig::default());
        let arr = alloc_obj(&mut vm, JSON_ARRAY);
        call(&mut vm, arr, "<init>", "()V", &[]);
        call(
            &mut vm,
            arr,
            "put",
            "(I)Lorg/json/JSONArray;",
            &[Value::Int(0)],
        );
        let is_null = call(&mut vm, arr, "isNull", "(I)Z", &[Value::Int(0)]);
        assert_eq!(is_null, Value::Int(0));
        let got_zero = call(&mut vm, arr, "getInt", "(I)I", &[Value::Int(0)]);
        assert_eq!(got_zero, Value::Int(0));
        let arr_str = call(&mut vm, arr, "toString", "()Ljava/lang/String;", &[]);
        assert_eq!(as_rust_str(&vm, arr_str), "[0]");

        // Negative index on optInt must return fallback, not index 0.
        let opt_args = [Value::Int(-1), Value::Int(9)];
        let opt_neg = call(&mut vm, arr, "optInt", "(II)I", &opt_args);
        assert_eq!(opt_neg, Value::Int(9));

        // Negative and huge sparse indices must fail cleanly with JSONException.
        let elem = str_val(&mut vm, "x");
        let put_io = "(ILjava/lang/Object;)Lorg/json/JSONArray;";
        let neg_args = [Value::Int(-1), elem.clone()];
        let neg_put = vm.invoke_instance(arr, "put", put_io, &neg_args);
        assert!(matches!(neg_put, Err(VmExit::Exception(t)) if t.class == JSON_EXCEPTION));
        let too_big = Value::Int((MAX_JSON_ARRAY_INDEX + 1) as i32);
        let huge_put = vm.invoke_instance(arr, "put", put_io, &[too_big, elem]);
        assert!(matches!(huge_put, Err(VmExit::Exception(t)) if t.class == JSON_EXCEPTION));

        // Deeply nested JSON must fail cleanly with JSONException, not stack overflow.
        let deep = format!("{}{}", "[".repeat(500), "]".repeat(500));
        let deep_arr = alloc_obj(&mut vm, JSON_ARRAY);
        let deep_s = str_val(&mut vm, &deep);
        let init_s = "(Ljava/lang/String;)V";
        let deep_res = vm.invoke_instance(deep_arr, "<init>", init_s, &[deep_s]);
        assert!(matches!(deep_res, Err(VmExit::Exception(t)) if t.class == JSON_EXCEPTION));
    }

    #[test]
    fn json_tokener_interop_reads_fields_from_returned_object() {
        let mut vm = Engine::new(Vec::new(), VmConfig::default());
        let tok = alloc_obj(&mut vm, JSON_TOKENER);
        let src = str_val(&mut vm, "{\"a\":\"ok\",\"n\":0}");
        call(&mut vm, tok, "<init>", "(Ljava/lang/String;)V", &[src]);
        let next = call(&mut vm, tok, "nextValue", "()Ljava/lang/Object;", &[]);
        let Value::Obj(parsed) = next else {
            panic!("expected JSONObject from JSONTokener.nextValue");
        };
        let ka = str_val(&mut vm, "a");
        let kn = str_val(&mut vm, "n");
        let get_s = "(Ljava/lang/String;)Ljava/lang/String;";
        let got_a = call(&mut vm, parsed, "getString", get_s, &[ka]);
        assert_eq!(as_rust_str(&vm, got_a), "ok");
        let got_n = call(&mut vm, parsed, "getInt", "(Ljava/lang/String;)I", &[kn]);
        assert_eq!(got_n, Value::Int(0));
    }
}
