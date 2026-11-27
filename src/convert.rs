//! CFML values to and from JSON.
//!
//! Everything that crosses to the service thread is JSON, because a `Value`
//! is a borrowed handle that cannot leave the call it came from.

use rustcfml_module::{abi, Ctx, Error, Result, Value};
use serde_json::{Map, Number, Value as Json};

/// A struct nested deeper than this is almost certainly a cycle (a struct
/// that contains itself), which would otherwise recurse until the stack goes.
const MAX_DEPTH: usize = 64;

pub fn to_json(v: Value<'_>) -> Result<Json> {
    to_json_at(v, 0)
}

fn to_json_at(v: Value<'_>, depth: usize) -> Result<Json> {
    if depth > MAX_DEPTH {
        return Err(Error::new(
            "value nested more than 64 levels deep — does a struct contain itself?",
        ));
    }
    Ok(match v.kind() {
        abi::ty::NULL => Json::Null,
        abi::ty::BOOL => Json::Bool(v.as_bool()?),
        abi::ty::INT => Json::Number(v.as_i64()?.into()),
        abi::ty::DOUBLE | abi::ty::TIMESPAN => {
            let d = v.as_f64()?;
            // Whole doubles go over as integers: a count of 3 should not
            // reach a tool schema, or a provider, as 3.0.
            if d.fract() == 0.0 && d.abs() < 9.0e15 {
                Json::Number((d as i64).into())
            } else {
                Number::from_f64(d).map(Json::Number).unwrap_or(Json::Null)
            }
        }
        abi::ty::STRING => Json::String(v.as_str()?.to_string()),
        abi::ty::ARRAY => {
            let n = v.len()?;
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                out.push(to_json_at(v.get(i), depth + 1)?);
            }
            Json::Array(out)
        }
        abi::ty::STRUCT => {
            let mut out = Map::new();
            for k in v.keys()? {
                out.insert(k.to_string(), to_json_at(v.key(k), depth + 1)?);
            }
            Json::Object(out)
        }
        abi::ty::QUERY => {
            // A query reads as an array of row structs, the shape a model
            // (and serializeJSON's struct form) expects.
            let cols = v.query_columns()?;
            let rows = v.query_row_count()?;
            let mut out = Vec::with_capacity(rows);
            for r in 0..rows {
                let mut row = Map::new();
                for (c, name) in cols.iter().enumerate() {
                    row.insert(name.to_string(), to_json_at(v.query_cell(r, c), depth + 1)?);
                }
                out.push(Json::Object(row));
            }
            Json::Array(out)
        }
        // Binaries, components, natives and functions have no JSON form;
        // their CFML string form is the most useful thing to hand a model.
        _ => Json::String(v.to_string()),
    })
}

pub fn to_cfml<'a>(ctx: &'a Ctx, v: &Json) -> Result<Value<'a>> {
    Ok(match v {
        Json::Null => ctx.null(),
        Json::Bool(b) => ctx.bool(*b),
        Json::Number(n) => match n.as_i64() {
            Some(i) => ctx.int(i),
            None => ctx.double(n.as_f64().unwrap_or(0.0)),
        },
        Json::String(s) => ctx.string(s),
        Json::Array(items) => {
            let arr = ctx.array_with_capacity(items.len());
            for item in items {
                arr.push(to_cfml(ctx, item)?)?;
            }
            arr
        }
        Json::Object(map) => {
            let s = ctx.strukt();
            for (k, val) in map {
                s.put(k, to_cfml(ctx, val)?)?;
            }
            s
        }
    })
}

/// An optional key of an options struct: absent, null and empty-string all
/// read as "not given".
pub fn opt<'a>(opts: Option<Value<'a>>, key: &str) -> Option<Value<'a>> {
    let o = opts?;
    if o.kind() != abi::ty::STRUCT || !o.has_key(key) {
        return None;
    }
    let v = o.key(key);
    if v.is_null() {
        return None;
    }
    if v.kind() == abi::ty::STRING && v.as_str().map(str::is_empty).unwrap_or(false) {
        return None;
    }
    Some(v)
}

pub fn opt_str(opts: Option<Value<'_>>, key: &str) -> Option<String> {
    opt(opts, key).map(|v| v.to_string())
}

pub fn opt_u64(opts: Option<Value<'_>>, key: &str) -> Result<Option<u64>> {
    match opt(opts, key) {
        None => Ok(None),
        Some(v) => {
            let n = v
                .as_f64()
                .map_err(|_| Error::expression(format!("{key} must be a number")))?;
            if n < 0.0 {
                return Err(Error::expression(format!("{key} must not be negative")));
            }
            Ok(Some(n as u64))
        }
    }
}

pub fn opt_f64(opts: Option<Value<'_>>, key: &str) -> Result<Option<f64>> {
    match opt(opts, key) {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .map(Some)
            .map_err(|_| Error::expression(format!("{key} must be a number"))),
    }
}

pub fn opt_bool(opts: Option<Value<'_>>, key: &str) -> Option<bool> {
    opt(opts, key).map(|v| v.is_true())
}

/// The first argument that is present and not null.
pub fn arg<'a>(args: &[Value<'a>], i: usize) -> Option<Value<'a>> {
    args.get(i).copied().filter(|v| !v.is_null())
}

pub fn is_struct(v: Value<'_>) -> bool {
    v.kind() == abi::ty::STRUCT
}

pub fn is_function(v: Value<'_>) -> bool {
    v.kind() == abi::ty::FUNCTION
}
