//! Fixtures, and the bridge from a recorded reference body to what a caller would hand in.
//!
//! Every name here is neutral on purpose: a host, a header and a directory are strings the caller
//! supplies, so the crate never learns one. The host `mail.example` and its subdomain are the
//! reference's own shape with a documentation domain in place of a real host.
#![allow(dead_code)] // each test binary links its own copy and uses a subset of these

use ingress_spool::{Header, Instant, NameParts, Payload, RawValue};
use serde_json::Value;

/// A limit no fixture in these tests reaches unless it says so: one mebibyte.
pub const LIMIT: usize = 1 << 20;

/// A header, or a panic naming the fixture that is wrong.
pub fn header(name: &str, value: &str) -> Header {
    Header::new(name, value).expect("the fixture's header is valid")
}

/// A message with no server headers.
pub fn payload(headers: &[(&str, &str)], contents: &str) -> Payload {
    payload_with(&[], headers, contents)
}

/// A message with both header lists.
pub fn payload_with(
    server_headers: &[(&str, &str)],
    headers: &[(&str, &str)],
    contents: &str,
) -> Payload {
    Payload::new(
        server_headers
            .iter()
            .map(|(name, value)| header(name, value))
            .collect(),
        headers
            .iter()
            .map(|(name, value)| header(name, value))
            .collect(),
        contents,
    )
}

/// An instant inside a second.
pub fn instant(seconds: i64, micros: u32) -> Instant {
    Instant::at(seconds, micros).expect("the fixture's instant is inside a second")
}

/// Name parts with no suffix.
pub fn parts(seconds: i64, micros: u32, pid: u32, host: &str) -> NameParts {
    parts_with(seconds, micros, pid, host, None)
}

/// Name parts with an optional suffix.
pub fn parts_with(
    seconds: i64,
    micros: u32,
    pid: u32,
    host: &str,
    suffix: Option<&str>,
) -> NameParts {
    NameParts::new(instant(seconds, micros), pid, host, suffix)
        .expect("the fixture's name parts are valid")
}

/// The names a caller found, as the plan takes them.
pub fn existing(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// A parsed body, as a caller's parse would describe it.
pub fn raw(value: &Value) -> RawValue {
    match value {
        Value::Null => RawValue::null(),
        Value::String(text) => RawValue::text(text),
        Value::Array(items) => RawValue::list(items.iter().map(raw).collect()),
        Value::Object(entries) => RawValue::map(
            entries
                .iter()
                .map(|(field, member)| (field.clone(), raw(member)))
                .collect(),
        ),
        Value::Bool(_) => RawValue::other("a boolean"),
        Value::Number(_) => RawValue::other("a number"),
    }
}

/// The reference's recorded answers, from `tests/vectors/reference.json`.
///
/// The file is the reference's output, captured by running it: the `shim.py` module imported by
/// path with a temporary watched directory, its clock, process id and host replaced for the name
/// cases, and `deliver` called for the delivery case. Nothing in it was written by hand.
pub fn reference() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/reference.json");
    let text = std::fs::read_to_string(path).expect("the reference vectors are present");
    serde_json::from_str(&text).expect("the reference vectors are JSON")
}

/// The cases in one section of the reference's answers, by name.
pub fn cases<'a>(section: &'a Value, key: &str) -> &'a [Value] {
    section[key]
        .as_array()
        .expect("a recorded case list")
        .as_slice()
}
