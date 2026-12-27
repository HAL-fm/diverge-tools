//! Reading an untrusted document: every shape it can take, and nothing assumed.
//!
//! This module is the only place that looks inside a document, so the two walks that consume one
//! ( [`crate::verify`] and [`Manifest::differs_from`] ) agree on what an entry is and on which
//! shapes are refused. A document arrives as a [`Value`], which means a caller that parsed JSON
//! somewhere else can hand one over; nothing here indexes, slices, or unwraps, so a document
//! shaped to break a walk is a refusal and not a panic.
//!
//! [`Manifest::differs_from`]: crate::Manifest::differs_from

use crate::error::Error;
use crate::value::Value;

/// One entry of a document, borrowed from it.
///
/// `urn`, `body`, `prev_hash` and `hash` are `Option` because the reference reads each with
/// `.get()` and distinguishes absent from null only where it cares. An absent urn is an unnamed
/// row, which the reference reports as `<unnamed>`; a urn that is present and is not text is a
/// refusal, because the reference sorted `None` against `str` and raised.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Entry<'a> {
    /// The entry's position in the document's own order, for a refusal that names it.
    pub(crate) index: usize,
    /// The urn, when the entry has one and it is text.
    pub(crate) urn: Option<&'a str>,
    /// The body, which may be absent.
    pub(crate) body: Option<&'a Value>,
    /// `prev_hash` as it was written, which may be absent or null.
    pub(crate) prev_hash: Option<&'a Value>,
    /// `hash` as it was written, which may be absent or null.
    pub(crate) hash: Option<&'a Value>,
}

impl Entry<'_> {
    /// The urn the reference sorts and reports with: the text, or the empty string when absent.
    pub(crate) fn sort_key(&self) -> &str {
        self.urn.unwrap_or("")
    }
}

/// The document's entries, in the document's own order.
///
/// # Errors
/// [`Error::DocumentNotAnObject`], [`Error::EntriesMissing`], [`Error::EntriesNotAnArray`],
/// [`Error::EntryNotAnObject`], [`Error::UrnNotAString`].
pub(crate) fn entries(document: &Value) -> Result<Vec<Entry<'_>>, Error> {
    let map = match document {
        Value::Object(map) => map,
        _ => return Err(Error::DocumentNotAnObject),
    };
    let items = match map.get("entries") {
        None => return Err(Error::EntriesMissing),
        Some(Value::Array(items)) => items,
        Some(_) => return Err(Error::EntriesNotAnArray),
    };
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let entry = match item {
            Value::Object(entry) => entry,
            _ => return Err(Error::EntryNotAnObject { index }),
        };
        let urn = match entry.get("urn") {
            None => None,
            Some(Value::Text(text)) => Some(text.as_str()),
            Some(_) => return Err(Error::UrnNotAString { index }),
        };
        out.push(Entry {
            index,
            urn,
            body: entry.get("body"),
            prev_hash: entry.get("prev_hash"),
            hash: entry.get("hash"),
        });
    }
    Ok(out)
}

/// A document's field, when the document is an object that has it.
pub(crate) fn field<'a>(document: &'a Value, name: &str) -> Option<&'a Value> {
    document.as_object().and_then(|map| map.get(name))
}
