//! Op decoding. The wire form is documented in packages/react-dom/src/ops.ts.

use serde_json::{Map, Value};

use crate::TreeError;

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Create { id: u64, tag: String, props: Map<String, Value> },
    Text { id: u64, text: String },
    SetProps { id: u64, set: Map<String, Value>, unset: Vec<String> },
    SetText { id: u64, text: String },
    Append { parent: u64, child: u64 },
    Insert { parent: u64, child: u64, before: u64 },
    Remove { parent: u64, child: u64 },
    Clear { container: u64 },
    /// The page-wide listener mask: events of this type go to the page for any node.
    Listen { event: String, on: bool },
    /// An attribute of the document root (`document.documentElement`) set, or removed (`None`).
    RootAttr { name: String, value: Option<String> },
    /// A CSS variable of the document root (`documentElement.style.setProperty`) set, or
    /// removed (`None`). Its value is CSS text.
    Var { name: String, value: Option<String> },
}

fn bad(index: usize, reason: impl Into<String>) -> TreeError {
    TreeError::BadOp { index, reason: reason.into() }
}

fn id_at(a: &[Value], n: usize, index: usize) -> Result<u64, TreeError> {
    a.get(n).and_then(Value::as_u64).ok_or_else(|| bad(index, format!("argument {n} must be a node id")))
}

fn str_at(a: &[Value], n: usize, index: usize) -> Result<String, TreeError> {
    a.get(n).and_then(Value::as_str).map(str::to_owned).ok_or_else(|| bad(index, format!("argument {n} must be a string")))
}

fn obj_at(a: &[Value], n: usize, index: usize) -> Result<Map<String, Value>, TreeError> {
    match a.get(n) {
        Some(Value::Object(m)) => Ok(m.clone()),
        Some(Value::Null) | None => Ok(Map::new()),
        _ => Err(bad(index, format!("argument {n} must be an object"))),
    }
}

fn decode_op(v: &Value, index: usize) -> Result<Op, TreeError> {
    let a = v.as_array().ok_or_else(|| bad(index, "op must be an array"))?;
    let code = a.first().and_then(Value::as_str).ok_or_else(|| bad(index, "op code must be a string"))?;
    let want = |n: usize| {
        if a.len() == n { Ok(()) } else { Err(bad(index, format!("`{code}` takes {} arguments", n - 1))) }
    };
    Ok(match code {
        "c" => {
            want(4)?;
            Op::Create { id: id_at(a, 1, index)?, tag: str_at(a, 2, index)?, props: obj_at(a, 3, index)? }
        }
        "t" => {
            want(3)?;
            Op::Text { id: id_at(a, 1, index)?, text: str_at(a, 2, index)? }
        }
        "p" => {
            want(4)?;
            let unset = match &a[3] {
                Value::Array(items) => items
                    .iter()
                    .map(|k| k.as_str().map(str::to_owned).ok_or_else(|| bad(index, "unset keys must be strings")))
                    .collect::<Result<Vec<_>, _>>()?,
                Value::Null => Vec::new(),
                _ => return Err(bad(index, "argument 3 must be an array")),
            };
            Op::SetProps { id: id_at(a, 1, index)?, set: obj_at(a, 2, index)?, unset }
        }
        "x" => {
            want(3)?;
            Op::SetText { id: id_at(a, 1, index)?, text: str_at(a, 2, index)? }
        }
        "a" => {
            want(3)?;
            Op::Append { parent: id_at(a, 1, index)?, child: id_at(a, 2, index)? }
        }
        "i" => {
            want(4)?;
            Op::Insert { parent: id_at(a, 1, index)?, child: id_at(a, 2, index)?, before: id_at(a, 3, index)? }
        }
        "r" => {
            want(3)?;
            Op::Remove { parent: id_at(a, 1, index)?, child: id_at(a, 2, index)? }
        }
        "clear" => {
            want(2)?;
            Op::Clear { container: id_at(a, 1, index)? }
        }
        "l" => {
            want(3)?;
            let on = a[2].as_bool().ok_or_else(|| bad(index, "argument 2 must be a boolean"))?;
            Op::Listen { event: str_at(a, 1, index)?, on }
        }
        "rattr" | "v" => {
            want(3)?;
            let value = match &a[2] {
                Value::Null => None,
                Value::String(s) => Some(s.clone()),
                _ => return Err(bad(index, "argument 2 must be a string or null")),
            };
            let name = str_at(a, 1, index)?;
            if code == "v" { Op::Var { name, value } } else { Op::RootAttr { name, value } }
        }
        other => return Err(bad(index, format!("unknown op `{other}`"))),
    })
}

/// Decodes one batch: the JSON text of an array of ops. Any malformed op fails the whole batch.
pub fn decode_batch(json: &str) -> Result<Vec<Op>, TreeError> {
    let v: Value = serde_json::from_str(json)?;
    let items = v.as_array().ok_or_else(|| bad(0, "a batch must be an array of ops"))?;
    items.iter().enumerate().map(|(i, op)| decode_op(op, i)).collect()
}
