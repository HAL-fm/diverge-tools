//! Helpers the tests share: a decoder into the crate's value type, and small builders.
//!
//! The crate has no decoder of its own, so a test that reads a document out of a JSON file decodes
//! it with `serde_json` (a dev-dependency only) and converts. That is the same step a caller
//! performs, which is why it is spelled out here rather than hidden in the crate.
#![allow(dead_code)]

use core_models::{Map, Value};

/// A JSON value as the crate's value.
pub fn value(json: &serde_json::Value) -> Value {
    match json {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(flag) => Value::Bool(*flag),
        serde_json::Value::Number(number) => number_value(number),
        serde_json::Value::String(text) => Value::text(text.as_str()),
        serde_json::Value::Array(items) => Value::Array(items.iter().map(value).collect()),
        serde_json::Value::Object(entries) => {
            let mut map = Map::new();
            for (name, item) in entries {
                map.insert(name.as_str(), value(item));
            }
            Value::Object(map)
        }
    }
}

fn number_value(number: &serde_json::Number) -> Value {
    if let Some(integer) = number.as_i64() {
        Value::Int(integer)
    } else if let Some(whole) = number.as_u64() {
        Value::UInt(whole)
    } else {
        number.as_f64().map_or(Value::Null, Value::Float)
    }
}

/// An object built from pairs, in the order given.
pub fn object(pairs: Vec<(&str, Value)>) -> Map {
    let mut map = Map::new();
    for (name, item) in pairs {
        map.insert(name, item);
    }
    map
}

/// An object of text values.
pub fn text_map(pairs: Vec<(&str, &str)>) -> Map {
    object(
        pairs
            .into_iter()
            .map(|(name, text)| (name, Value::text(text)))
            .collect(),
    )
}

/// A list of names, for comparing against an accessor that returns owned strings.
pub fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

/// Walk a document by name.
pub fn get<'a>(document: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut current = document;
    for name in path {
        current = current.as_object()?.get(name)?;
    }
    Some(current)
}

/// Read a text field at a path.
pub fn text_at<'a>(document: &'a Value, path: &[&str]) -> Option<&'a str> {
    get(document, path)?.as_text()
}
