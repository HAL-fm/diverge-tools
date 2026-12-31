//! `redact` — sensitive-data redaction for text and nested payloads.
//!
//! Port of the estate's redaction engine: `security/redactor.py` and `security/scrubber.py` with their
//! catalog and four tests. Three signals decide a redaction, and they are deliberately independent:
//!
//! * **shape** — a value that looks like a known secret format (`patterns`);
//! * **meaning** — a field whose *name* says it holds a secret, even when the value has no
//!   recognisable shape (`sensitive_keys`);
//! * **identity** — a literal the operator registered, so a value that matches nothing still gets
//!   masked because we were told it is a secret (`literals`).
//!
//! Pattern-only redaction cannot see a field's meaning, which is why the key-name signal exists: a
//! token that does not look like any known token format (`sk-live-…`) is still a token.
//!
//! # What is redacted here, and what is not
//!
//! This crate redacts the values it is given and the buffers it owns. A `&str` the caller still holds
//! is **not** wiped — that memory is the caller's, and claiming otherwise would be a lie the layer
//! cannot support. [`Redactor::redact_text_in_place`] takes a `&mut String` precisely so it *can*
//! wipe what it replaces, and [`Redactor::scrub_literals`] clears the registered literals through
//! `zeroize` so a rotation does not leave them in this process.
//!
//! # Deliberate deviations from the Python reference
//!
//! The reference's catalog is too loose in ways its own notes record; this port fixes them at the
//! point where a regex cannot express the distinction, by validating a candidate match before it is
//! accepted:
//!
//! * **Phone numbers are read by a scanner, not a regex.** The reference pattern matched any long
//!   digit run, every IPv4 address and version string, and left the leading `+` of an international
//!   number in the clear. The rules that matter — groups of at most eight digits, parentheses
//!   anywhere in the number, a `-`, `.` or space between groups, and a space allowed between short
//!   groups so `1234567 555-010-0199` stays two tokens — are not expressible without lookarounds, so
//!   they are stated in [`phone_span`]. A candidate is then validated: 7–15 digits, and not a dotted
//!   quad, a version or a date. An unclosed parenthesis is included in the span rather than ending
//!   it, because a typo in a log line is not a reason to print an area code.
//! * **IPv6.** The reference had no IPv6 pattern, so an address was pure PII leakage. Added, and the
//!   candidate span is the *whole* address — compressed forms included — validated with
//!   [`std::net::Ipv6Addr`]. A regex alone cannot: `2001:db8::1` matches a prefix of itself in any
//!   reasonable pattern, which leaves `:1` in the clear.
//! * **Quoted secrets.** The reference could not see `password="…"` in free text at all — only in a
//!   dictionary, by key name. `key_value_secret` now covers quoted, bare and single-quoted forms, and
//!   a quoted key (`"password": "…"`) as it appears in a log line.
//! * **Sensitive keys holding containers.** The reference recursed into a dict/list value instead of
//!   masking it, so `{"token": ["a"]}` passed through. Masking is now the default; the old behaviour
//!   is available as [`ContainerPolicy::Recurse`].
//! * **`url_creds`.** The shipped pattern's character class is malformed (`[^:***@\s]`); it matches
//!   here as the intent reads — `scheme://user:password@`.
//! * **Literals use the full mask** even under `partial` or `hash`, exactly as the reference does: a
//!   literal is registered as a whole secret, and a two-character fragment of it is not a redaction.
//!
//! Everything else — mask styles, `[HASH:name:digest12]`, the `key:<name>` hit naming, skipping
//! `null` and `""` under a sensitive key, pattern order — is the reference's behaviour.
//!
//! # Example
//!
//! ```
//! use redact::{Redactor, Value};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let redactor = Redactor::defaults()?;
//!
//!     // Shape: a value that looks like a known secret, found in free text.
//!     let text = redactor.redact_text("request from 198.51.100.7 sent by user@example.com");
//!     assert!(text.was_redacted());
//!     let out = text.text().expect("text in, text out");
//!     assert!(!out.contains("198.51.100.7"));
//!     assert!(!out.contains("user@example.com"));
//!     assert!(out.contains("[REDACTED:email]"));
//!
//!     // Meaning: a field whose name says it holds a secret, whatever the value looks like.
//!     let payload: Value = r#"{"tenant": "acme", "api_key": "two plain words"}"#.parse()?;
//!     let document = redactor.redact(&payload);
//!     assert_eq!(
//!         document.data["api_key"],
//!         Value::String("[REDACTED:api_key]".to_owned())
//!     );
//!     assert_eq!(document.data["tenant"], Value::String("acme".to_owned()));
//!
//!     // The hit list names the category, never the value.
//!     assert_eq!(document.counts().get("key:api_key").copied(), Some(1));
//!     Ok(())
//! }
//! ```

use regex::{Regex, RegexBuilder};
use serde_json::Map;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv6Addr;
use zeroize::{Zeroize, Zeroizing};

pub use serde_json::Value;

/// The catalog bundled with the crate, the reference's with the deviations above applied.
pub const DEFAULT_CATALOG: &str = include_str!("patterns.json");

/// How a matched value is replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskStyle {
    /// `[REDACTED:<name>]` — the default, and the only style that leaks nothing.
    Full,
    /// First and last two characters kept when the match is longer than six characters.
    Partial,
    /// `[HASH:<name>:<first 12 hex of sha256>]` — stable within a corpus, useless outside it.
    Hash,
}

impl MaskStyle {
    /// Parse the catalog's spelling.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "full" => Some(Self::Full),
            "partial" => Some(Self::Partial),
            "hash" => Some(Self::Hash),
            _ => None,
        }
    }
}

/// What to do with a sensitive key whose value is an object or a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerPolicy {
    /// Replace the whole value with the mask. The default: a container under `token` is still a token.
    Mask,
    /// Descend into the container and redact its leaves. The reference's behaviour, kept for
    /// payloads whose structure is itself the thing being audited.
    Recurse,
}

impl ContainerPolicy {
    /// Parse the catalog's spelling.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "mask" => Some(Self::Mask),
            "recurse" => Some(Self::Recurse),
            _ => None,
        }
    }
}

/// Why a catalog or pattern was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    message: String,
}

impl Error {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// A redaction catalog: the data an operator supplies, before compilation.
#[derive(Debug, Clone)]
pub struct Catalog {
    /// `(name, regex)` in the order they are applied.
    pub patterns: Vec<(String, String)>,
    /// How matches are replaced.
    pub mask_style: MaskStyle,
    /// Field names (compared case-insensitively) whose values are secrets whatever they look like.
    pub sensitive_keys: BTreeSet<String>,
    /// What to do when such a field holds a container.
    pub containers: ContainerPolicy,
    /// Registered literal secrets.
    pub literals: Vec<String>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self::defaults()
    }
}

/// Compile a catalog pattern. The reference compiles every pattern with `re.IGNORECASE`, so this
/// does too — a lowercase `akiaiosfodnn7example` is the same secret as an uppercase one.
fn compile_pattern(regex: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(regex).case_insensitive(true).build()
}

impl Catalog {
    /// The catalog bundled with the crate.
    ///
    /// # Panics
    /// Never in a release build: the bundled asset is parsed by a test. If it were corrupt, that test
    /// fails before this can ship.
    #[must_use]
    pub fn defaults() -> Self {
        Self::from_json(DEFAULT_CATALOG).expect("the bundled catalog parses (asserted by a test)")
    }

    /// Load a catalog from the reference's JSON shape.
    ///
    /// # Errors
    /// Malformed JSON, an unknown `mask_style` or `sensitive_key_containers`, or a pattern that is
    /// not a string (or an object with a `regex` string).
    pub fn from_json(text: &str) -> Result<Self, Error> {
        let data: Value =
            serde_json::from_str(text).map_err(|e| Error::new(format!("catalog: {e}")))?;
        let object = data
            .as_object()
            .ok_or_else(|| Error::new("catalog: the document must be a JSON object"))?;

        // An unknown key is a typo, and a typo here turns a signal off. `sensitive_key` where
        // `sensitive_keys` was meant would otherwise load cleanly and redact by shape alone.
        const ACCEPTED: [&str; 5] = [
            "patterns",
            "sensitive_keys",
            "literals",
            "mask_style",
            "sensitive_key_containers",
        ];
        let mut unknown: Vec<&str> = object
            .keys()
            .map(String::as_str)
            .filter(|key| !ACCEPTED.contains(key))
            .collect();
        if !unknown.is_empty() {
            unknown.sort_unstable();
            return Err(Error::new(format!(
                "catalog: unknown field(s) {}; accepted fields are {}",
                unknown.join(", "),
                ACCEPTED.join(", ")
            )));
        }

        // Every field is either absent or the type the catalog names. A field of the wrong type is a
        // refusal, not a default: silently dropping `sensitive_keys` turns redaction off while the
        // operator believes it is on, which is worse than not loading at all.
        let patterns = match object.get("patterns") {
            None => Vec::new(),
            Some(Value::Object(entries)) => {
                let mut patterns = Vec::with_capacity(entries.len());
                for (name, spec) in entries {
                    let regex = match spec {
                        Value::String(regex) => regex.clone(),
                        Value::Object(inner) => match inner.get("regex") {
                            Some(Value::String(regex)) => regex.clone(),
                            Some(other) => {
                                return Err(Error::new(format!(
                                    "pattern '{name}' has a `regex` that is not a string: {other}"
                                )));
                            }
                            None => {
                                return Err(Error::new(format!("pattern '{name}' has no `regex`")));
                            }
                        },
                        other => {
                            return Err(Error::new(format!(
                                "pattern '{name}' must be a string or an object, found {other}"
                            )));
                        }
                    };
                    patterns.push((name.clone(), regex));
                }
                patterns
            }
            Some(other) => {
                return Err(Error::new(format!(
                    "catalog `patterns` must be an object, found {other}"
                )));
            }
        };

        let mask_style = match object.get("mask_style") {
            None => MaskStyle::Full,
            Some(Value::String(name)) => MaskStyle::parse(name)
                .ok_or_else(|| Error::new(format!("unknown mask_style '{name}'")))?,
            Some(other) => {
                return Err(Error::new(format!(
                    "catalog `mask_style` must be a string, found {other}"
                )));
            }
        };
        let containers = match object.get("sensitive_key_containers") {
            None => ContainerPolicy::Mask,
            Some(Value::String(name)) => ContainerPolicy::parse(name)
                .ok_or_else(|| Error::new(format!("unknown sensitive_key_containers '{name}'")))?,
            Some(other) => {
                return Err(Error::new(format!(
                    "catalog `sensitive_key_containers` must be a string, found {other}"
                )));
            }
        };
        let sensitive_keys = string_array(object, "sensitive_keys")?
            .into_iter()
            .map(|key| key.to_lowercase())
            .collect();
        // An empty literal would mask every position in every string, so it is ignored here exactly
        // as `register_literal` ignores it.
        let literals = string_array(object, "literals")?
            .into_iter()
            .filter(|l| !l.is_empty())
            .collect();

        Ok(Self {
            patterns,
            mask_style,
            sensitive_keys,
            containers,
            literals,
        })
    }
}

/// Read a field that must be an array of strings, or refuse the catalog.
fn string_array(object: &Map<String, Value>, field: &str) -> Result<Vec<String>, Error> {
    match object.get(field) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                item.as_str().map(str::to_owned).ok_or_else(|| {
                    Error::new(format!(
                        "catalog `{field}` entry {index} is not a string: {item}"
                    ))
                })
            })
            .collect(),
        Some(other) => Err(Error::new(format!(
            "catalog `{field}` must be an array, found {other}"
        ))),
    }
}

/// The compiled engine.
#[derive(Debug)]
pub struct Redactor {
    compiled: Vec<(String, Regex)>,
    /// Literal → the name it is reported under. Held in `Zeroizing` so a rotation wipes them.
    literals: Vec<(Zeroizing<String>, String)>,
    mask_style: MaskStyle,
    sensitive_keys: BTreeSet<String>,
    containers: ContainerPolicy,
}

/// What was redacted, and what was found.
#[derive(Debug, Clone)]
pub struct Redaction {
    /// The redacted value: a string in, a string out; a document in, a document out.
    pub data: Value,
    /// One entry per redaction, in the order they were applied. `key:<name>` for key-name hits, the
    /// pattern or literal name otherwise. Category only — never the value.
    pub redacted: Vec<String>,
}

impl Redaction {
    /// Whether anything was redacted.
    #[must_use]
    pub fn was_redacted(&self) -> bool {
        !self.redacted.is_empty()
    }

    /// Category → number of redactions, for an audit line.
    #[must_use]
    pub fn counts(&self) -> BTreeMap<&str, usize> {
        let mut counts = BTreeMap::new();
        for name in &self.redacted {
            *counts.entry(name.as_str()).or_insert(0) += 1;
        }
        counts
    }

    /// The redacted text, when the input was text or a JSON string.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.data.as_str()
    }
}

impl Redactor {
    /// Compile a catalog.
    ///
    /// # Errors
    /// A pattern that the `regex` crate cannot compile.
    pub fn new(catalog: Catalog) -> Result<Self, Error> {
        let mut compiled = Vec::with_capacity(catalog.patterns.len());
        for (name, regex) in &catalog.patterns {
            let compiled_regex = compile_pattern(regex)
                .map_err(|e| Error::new(format!("pattern '{name}' does not compile: {e}")))?;
            compiled.push((name.clone(), compiled_regex));
        }
        Ok(Self {
            compiled,
            literals: catalog
                .literals
                .iter()
                .map(|literal| (Zeroizing::new(literal.clone()), "secret-literal".to_owned()))
                .collect(),
            mask_style: catalog.mask_style,
            sensitive_keys: catalog.sensitive_keys,
            containers: catalog.containers,
        })
    }

    /// Compile the catalog bundled with the crate.
    ///
    /// # Errors
    /// Only if the bundled asset stops compiling, which a test asserts it does.
    pub fn defaults() -> Result<Self, Error> {
        Self::new(Catalog::defaults())
    }

    /// Add a pattern after construction.
    ///
    /// # Errors
    /// A pattern that the `regex` crate cannot compile.
    pub fn register_pattern(&mut self, name: &str, regex: &str) -> Result<(), Error> {
        let compiled = compile_pattern(regex)
            .map_err(|e| Error::new(format!("pattern '{name}' does not compile: {e}")))?;
        self.compiled.push((name.to_owned(), compiled));
        Ok(())
    }

    /// Register a literal secret. An empty literal is ignored, as in the reference.
    pub fn register_literal(&mut self, secret: &str, name: &str) {
        if secret.is_empty() {
            return;
        }
        self.literals
            .push((Zeroizing::new(secret.to_owned()), name.to_owned()));
    }

    /// Drop every registered literal, zeroizing each first. Call on rotation or shutdown.
    pub fn scrub_literals(&mut self) {
        for (literal, _) in &mut self.literals {
            literal.zeroize();
        }
        self.literals.clear();
    }

    /// Redact free text.
    #[must_use]
    pub fn redact_text(&self, text: &str) -> Redaction {
        let mut redacted = Vec::new();
        let out = self.apply(text, &mut redacted);
        Redaction {
            data: Value::String(out),
            redacted,
        }
    }

    /// Redact free text, wiping the buffer that held the plaintext.
    ///
    /// The replaced string is zeroized before the redacted text is written back, so the caller's
    /// own buffer does not keep a copy of what was just redacted. This is the only entry point that
    /// can make that claim: a `&str` the caller still holds is the caller's memory.
    pub fn redact_text_in_place(&self, text: &mut String) -> Redaction {
        let redaction = self.redact_text(text);
        let mut plaintext = std::mem::take(text);
        plaintext.zeroize();
        if let Some(redacted) = redaction.data.as_str() {
            text.push_str(redacted);
        }
        redaction
    }

    /// Redact a JSON document: strings anywhere, and sensitive keys, and containers under them.
    #[must_use]
    pub fn redact(&self, payload: &Value) -> Redaction {
        let mut redacted = Vec::new();
        let data = self.walk(payload, &mut redacted);
        Redaction { data, redacted }
    }

    fn apply(&self, text: &str, redacted: &mut Vec<String>) -> String {
        let mut current = text.to_owned();
        for (name, regex) in &self.compiled {
            // The phone grammar is a scanner, not a regex: "a space separates groups only inside a
            // parenthesised number" is not a thing a pattern without lookarounds can say, and the
            // cost of approximating it was a leaked `+1 ` and a card sliced in half.
            current = if name == "phone" {
                self.apply_phone(&current, redacted)
            } else {
                self.apply_pattern(name, regex, &current, redacted)
            };
        }
        for (literal, name) in &self.literals {
            if current.contains(literal.as_str()) {
                redacted.push(name.clone());
                // The reference always uses the full mask for a literal, whatever the style: a
                // two-character fragment of a whole secret is not a redaction.
                current = current.replace(literal.as_str(), &self.mask_full(name));
            }
        }
        current
    }

    fn apply_pattern(
        &self,
        name: &str,
        regex: &Regex,
        text: &str,
        redacted: &mut Vec<String>,
    ) -> String {
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        let mut cursor = 0;
        while cursor <= text.len() {
            let Some(found) = regex.find_at(text, cursor) else {
                break;
            };
            match refine(name, text, found.start(), found.end()) {
                Some((start, end)) => {
                    out.push_str(&text[copied..start]);
                    out.push_str(&self.mask(name, &text[start..end]));
                    redacted.push(name.to_owned());
                    copied = end;
                    cursor = end.max(start + 1);
                }
                // A refused candidate must not hide what it straddles, and must not be re-entered one
                // byte at a time either: for a digit or hex run, the whole run is one thing, so the
                // scan resumes after it. Resuming inside is what left half a card number beside a
                // mask, and what made a long run of colons quadratic.
                None => cursor = refusal_advance(name, text, found.start()),
            }
        }
        if copied == 0 {
            return text.to_owned();
        }
        out.push_str(&text[copied..]);
        out
    }

    fn apply_phone(&self, text: &str, redacted: &mut Vec<String>) -> String {
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        let mut index = 0;
        while index < text.len() {
            let ch = text[index..].chars().next().unwrap_or('\0');
            let started = matches!(ch, '+' | '(') || ch.is_ascii_digit();
            if started {
                match phone_span(text, index) {
                    (Some(end), _) => {
                        out.push_str(&text[copied..index]);
                        out.push_str(&self.mask("phone", &text[index..end]));
                        redacted.push("phone".to_owned());
                        copied = end;
                        index = end;
                    }
                    // A resume that does not advance is a loop, so the step is taken here as well as
                    // inside the scanner: the invariant lives at the one place that could violate it.
                    (None, resume) => {
                        index = next_boundary(
                            text,
                            if resume > index {
                                resume
                            } else {
                                index + ch.len_utf8()
                            },
                        );
                    }
                }
                continue;
            }
            index += ch.len_utf8();
        }
        if copied == 0 {
            return text.to_owned();
        }
        out.push_str(&text[copied..]);
        out
    }

    fn mask_full(&self, name: &str) -> String {
        format!("[REDACTED:{name}]")
    }

    fn mask(&self, name: &str, value: &str) -> String {
        match self.mask_style {
            MaskStyle::Full => self.mask_full(name),
            MaskStyle::Hash => {
                // The crate's own copy of the secret is wiped as soon as the digest exists.
                let scratch = Zeroizing::new(value.to_owned());
                let digest = Sha256::digest(scratch.as_bytes());
                let mut hex = String::with_capacity(12);
                for byte in &digest[..6] {
                    let _ = std::fmt::Write::write_fmt(&mut hex, format_args!("{byte:02x}"));
                }
                format!("[HASH:{name}:{hex}]")
            }
            MaskStyle::Partial => {
                let chars: Vec<char> = value.chars().collect();
                if chars.len() > 6 {
                    let head: String = chars[..2].iter().collect();
                    let tail: String = chars[chars.len() - 2..].iter().collect();
                    format!("{head}...{tail}")
                } else {
                    self.mask_full(name)
                }
            }
        }
    }

    fn walk(&self, node: &Value, redacted: &mut Vec<String>) -> Value {
        match node {
            Value::String(text) => {
                let out = self.apply(text, redacted);
                Value::String(out)
            }
            Value::Object(map) => {
                let mut out = Map::with_capacity(map.len());
                for (key, value) in map {
                    let sensitive = self.sensitive_keys.contains(&key.to_lowercase());
                    let is_container = matches!(value, Value::Object(_) | Value::Array(_));
                    if sensitive
                        && !is_blank(value)
                        && !(is_container && self.containers == ContainerPolicy::Recurse)
                    {
                        redacted.push(format!("key:{key}"));
                        out.insert(key.clone(), Value::String(self.mask_full(key)));
                    } else {
                        out.insert(key.clone(), self.walk(value, redacted));
                    }
                }
                Value::Object(out)
            }
            Value::Array(items) => {
                Value::Array(items.iter().map(|item| self.walk(item, redacted)).collect())
            }
            other => other.clone(),
        }
    }
}

fn is_blank(value: &Value) -> bool {
    matches!(value, Value::Null) || value.as_str() == Some("")
}

/// Overwrite a set of buffers in place, returning how many were scrubbed.
///
/// The port of the reference's `MemoryScrubber.scrub` for the buffers this process owns: call it
/// when a secret is rotated, revoked or on shutdown. The reference also forced a GC pass, which Rust
/// has no equivalent of and no need for — a `Vec<u8>` zeroed here is zeroed.
pub fn scrub_buffers(buffers: &mut [Vec<u8>]) -> usize {
    for buffer in buffers.iter_mut() {
        // Zeroize the slice, not the `Vec`: `Vec::zeroize` also clears the length, which leaves the
        // heap bytes to be overwritten by whatever gets the allocation next.
        buffer.as_mut_slice().zeroize();
    }
    buffers.len()
}

// --- per-kind validation ----------------------------------------------------

/// A regex cannot count digits, know that `2001:db8::1` is one address, or tell a card number from a
/// long id. So every candidate is refined here before it is accepted.
///
/// A refused candidate returns `None` and the scan resumes after the run it sits in; an accepted one
/// returns the exact span to replace, which is not always the span the regex reported (a
/// sentence-final full stop is not part of an address).
fn refine(name: &str, text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let candidate = &text[start..end];
    match name {
        "ipv6" => {
            // A trailing `.` ends a sentence; a trailing `:` may be part of `fe80::`. Extra leading
            // colons are typography rather than part of the address — `:::` is not a prefix of
            // `::1` in any syntax, and refusing the whole run left the address in the clear.
            let trimmed = candidate.trim_end_matches('.');
            let mut boundary = 0;
            for byte in trimmed.bytes() {
                if byte == b':' && boundary < 8 {
                    boundary += 1;
                } else {
                    break;
                }
            }
            for skip in 0..=boundary {
                let slice = trimmed.get(skip..)?;
                // `::` alone parses as the unspecified address; masking a bare run of colons hides
                // nothing and reports a finding that is not one. An address needs a hex digit.
                if !slice.chars().any(|c| c.is_ascii_hexdigit()) {
                    continue;
                }
                if slice.parse::<Ipv6Addr>().is_ok() {
                    return Some((start + skip, start + skip + slice.len()));
                }
            }
            None
        }
        // A run of 13–19 digits may be a card number; the Luhn check is what makes it one.
        "card_number" => {
            let digits: String = candidate.chars().filter(char::is_ascii_digit).collect();
            if (13..=19).contains(&digits.len()) && luhn_valid(&digits) {
                Some((start, end))
            } else {
                None
            }
        }
        // An operator's own pattern is theirs to get right.
        _ => Some((start, end)),
    }
}

/// Where to resume after a refused candidate.
///
/// For a run of digits or hex-and-colons the whole run is one thing: resuming inside it re-matches a
/// tail of the same token, which is how half a card number ends up beside a mask — and how a run of
/// 100k colons becomes quadratic. Anywhere else, resume one character in so a real match the loose
/// span swallowed is still found.
fn refusal_advance(name: &str, text: &str, start: usize) -> usize {
    let in_run: fn(char) -> bool = match name {
        "ipv6" => |c: char| c.is_ascii_hexdigit() || c == ':' || c == '.',
        "card_number" | "credit_card" | "ssn" | "phone" => {
            |c: char| c.is_ascii_digit() || matches!(c, ' ' | '-' | '.' | '(' | ')')
        }
        _ => return next_boundary(text, start + 1),
    };
    let mut index = start;
    for (offset, ch) in text[start..].char_indices() {
        if !in_run(ch) {
            break;
        }
        index = start + offset + ch.len_utf8();
    }
    index.max(next_boundary(text, start + 1))
}

/// The next character boundary at or after `from`, so a resumed scan never splits a character.
fn next_boundary(text: &str, from: usize) -> usize {
    let mut index = from.min(text.len());
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

/// Read a phone number starting at `start`, if there is one.
///
/// The grammar the reference approximates with one regex, stated exactly:
///
/// * an optional leading `+`;
/// * groups of at most eight digits, each optionally wrapped in parentheses;
/// * a `-` or `.` between groups, with optional spaces around it;
/// * a bare space between groups when both groups are short (at most four digits) — that is what
///   stops `1234567 555-010-0199` being read as one number while still masking `555 010 0199`;
/// * a parenthesis may open only while the candidate is not yet a complete number, so two numbers
///   written `(555) 010-0199 (555) 010-0100` do not merge into one rejected span;
/// * an unclosed parenthesis is not a reason to leave the area code in the clear: the `(` falls
///   inside the masked span.
fn phone_span(text: &str, start: usize) -> (Option<usize>, usize) {
    // A candidate begins at a number boundary. Starting inside one is what made a refused date come
    // back as its own tail, and what turned a run of `(1) ` into a scan of every suffix.
    let fallback = start + text[start..].chars().next().map_or(1, char::len_utf8);
    // A date is not the start of a phone number, and letting one merge with the number beside it
    // produced an over-long candidate whose refusal skipped the real number too.
    if is_iso_date_at(text.as_bytes(), start) {
        return (None, fallback);
    }
    if let Some(previous) = text[..start].chars().next_back() {
        let before = &text[..start - previous.len_utf8()];
        let blocked = match previous {
            // An outer parenthesis may wrap a parenthesised number: `((555) 010-0199)`.
            '(' => false,
            // After a closing parenthesis the digits belong to the group that just closed.
            ')' => true,
            // A hyphen or dot is part of a number only when it sits between two digits, as in a
            // date or a version. After a word or a bracket it is punctuation.
            '-' | '.' => before
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_digit()),
            other => other.is_ascii_digit(),
        };
        if blocked {
            return (None, fallback);
        }
    }
    let bytes = text.as_bytes();
    let mut index = start;
    let mut digits = 0usize;
    let mut separators = 0usize;
    let mut formatted = 0usize;
    let mut group_digits = 0usize;
    let mut open_paren = false;
    let mut has_paren = false;

    if bytes.get(index) == Some(&b'+') {
        index += 1;
    }

    loop {
        // Bound the work per candidate. Without this a run of short groups is rescanned to the end of
        // the input from every position that starts one, which is quadratic on `(1) ` repeated.
        if digits > 15 || index - start > 40 {
            break;
        }
        match bytes.get(index).copied() {
            Some(b'(') if !open_paren && group_digits == 0 && digits < 7 => {
                has_paren = true;
                open_paren = true;
                index += 1;
            }
            Some(b')') if open_paren && group_digits > 0 => {
                open_paren = false;
                group_digits = 0;
                index += 1;
            }
            Some(c) if c.is_ascii_digit() => {
                if group_digits >= 8 {
                    break;
                }
                digits += 1;
                group_digits += 1;
                index += 1;
            }
            Some(b'-' | b'.') => {
                // Not refused inside a parenthesis: an unclosed `(` is a typo, and the mask should
                // take the area code with it rather than stop at it.
                separators += 1;
                formatted += 1;
                group_digits = 0;
                index += 1;
                while bytes.get(index) == Some(&b' ') {
                    index += 1;
                }
            }
            Some(b' ') => {
                let mut look = index;
                while bytes.get(look) == Some(&b' ') {
                    look += 1;
                }
                match bytes.get(look).copied() {
                    // A space beside a hyphen or dot is part of that separator.
                    Some(b'-' | b'.') => index = look,
                    Some(b'(') if digits < 7 => {
                        separators += 1;
                        group_digits = 0;
                        index = look;
                    }
                    // A bare space joins two short groups: `555 010 0199`, but not
                    // `1234567 555-010-0199`. A number already marked by a `+` or a parenthesis may
                    // have longer groups, as in `+49 (0) 30 123456`. A hyphen- or dot-formatted
                    // number never continues across a space, which keeps
                    // `555-010-0199 555-010-0100` two numbers rather than one refused span.
                    Some(c)
                        if c.is_ascii_digit() && formatted == 0 && {
                            let next = digits_at(bytes, look);
                            let marked = has_paren || bytes.get(start) == Some(&b'+');
                            if marked {
                                group_digits <= 8 && next <= 8
                            } else {
                                group_digits <= 4 && next <= 4
                            }
                        } =>
                    {
                        separators += 1;
                        group_digits = 0;
                        index = look;
                    }
                    _ => break,
                }
            }
            _ => break,
        }
        if index >= bytes.len() {
            break;
        }
    }

    if digits > 15 || index - start > 40 {
        // Too long to be one number. The candidate stops at the digit bound, so a differently
        // formatted token may sit just past it — `1234 5678 9012 3456 555-010-0199` — and the search
        // for one runs to the end of the whole run, not to the end of the candidate.
        let run_end = end_of_run(bytes, start, |c| {
            c.is_ascii_digit() || matches!(c, b' ' | b'-' | b'.' | b'(' | b')')
        });
        if let Some(resume) = formatted_token_start(bytes, start, run_end) {
            return (None, resume);
        }
        // Otherwise the whole run is one thing and is skipped whole, so a card or an id is never left
        // half-masked beside a phone mask.
        return (None, run_end);
    }
    if !(7..=15).contains(&digits) || (separators == 0 && !has_paren) {
        // A bare digit run is an id, a build number or a timestamp far more often than a phone; the
        // run is skipped whole rather than rescanned from each of its digits.
        if separators == 0 {
            return (None, end_of_run(bytes, start, |c: u8| c.is_ascii_digit()));
        }
        return (None, fallback);
    }
    let span = &text[start..index];
    if looks_like_phone(span) {
        (Some(index), index)
    } else {
        // A date or an address: a real number may be written beside it, so look from the next
        // position rather than past the whole run.
        (None, fallback)
    }
}

/// The start of the first space-separated token in `start..end` that carries a hyphen or a dot.
fn formatted_token_start(bytes: &[u8], start: usize, end: usize) -> Option<usize> {
    let mut token: Option<usize> = None;
    // Never returns `start`: the candidate already begins at that token, so "resuming" there is
    // resuming where we are, which is an infinite loop rather than a scan.
    for (offset, byte) in bytes.get(start..end)?.iter().enumerate() {
        if *byte == b' ' {
            token = None;
            continue;
        }
        token.get_or_insert(start + offset);
        if matches!(*byte, b'-' | b'.')
            && let Some(begin) = token
            && begin > start
        {
            return Some(begin);
        }
    }
    None
}

/// The end of the run of `class` characters that begins at `from`.
fn end_of_run(bytes: &[u8], from: usize, class: impl Fn(u8) -> bool) -> usize {
    let mut index = from;
    while let Some(c) = bytes.get(index) {
        if !class(*c) {
            break;
        }
        index += 1;
    }
    index.max(from + 1)
}

/// Whether a `YYYY-MM-DD` shape begins at `at`.
fn is_iso_date_at(bytes: &[u8], at: usize) -> bool {
    let window = bytes.get(at..at + 10);
    match window {
        Some(w) => {
            w[4] == b'-'
                && w[7] == b'-'
                && w[..4].iter().all(u8::is_ascii_digit)
                && w[5..7].iter().all(u8::is_ascii_digit)
                && w[8..10].iter().all(u8::is_ascii_digit)
        }
        None => false,
    }
}

/// How many digits run from `at`.
fn digits_at(bytes: &[u8], at: usize) -> usize {
    let mut count = 0;
    while let Some(c) = bytes.get(at + count) {
        if !c.is_ascii_digit() {
            break;
        }
        count += 1;
    }
    count
}

fn looks_like_phone(candidate: &str) -> bool {
    let digits = candidate.chars().filter(char::is_ascii_digit).count();
    if !(7..=15).contains(&digits) {
        return false;
    }
    let groups: Vec<&str> = candidate
        .trim_start_matches('+')
        .split([' ', '.', '-'])
        .map(|group| group.trim_matches(['(', ')']))
        .filter(|group| !group.is_empty())
        .collect();
    let short_numeric = |group: &&str| {
        !group.is_empty() && group.len() <= 3 && group.chars().all(|c| c.is_ascii_digit())
    };
    let all_short = groups.iter().all(short_numeric);
    // A dotted quad is an address, not a number to call: four groups, none longer than three.
    if groups.len() == 4 && all_short {
        return false;
    }
    // Three or more short groups are a version (`1.2.3`, `1.2.3.4.5`) rather than a phone: a phone's
    // last group is four digits, a version's is not.
    if groups.len() >= 3 && all_short && digits <= 6 {
        return false;
    }
    // A date written with dots or hyphens: three numeric groups with a four-digit year at one end
    // and at most two digits elsewhere. `555.010.0199` has three-digit groups and is not a date.
    let numeric = |group: &&str| group.chars().all(|c| c.is_ascii_digit());
    let date_shaped = groups.len() == 3
        && groups.iter().all(numeric)
        && ((groups[0].len() == 4 && groups[1].len() <= 2 && groups[2].len() <= 2)
            || (groups[2].len() == 4 && groups[0].len() <= 2 && groups[1].len() <= 2));
    if date_shaped {
        return false;
    }
    // `2026-01-02`, and `2026-01-02 10` as a candidate span: a date with a time beside it is still a
    // date, and leaving `:00` behind is the fragment the pattern shape invites.
    let bytes = candidate.as_bytes();
    let is_iso_date = bytes.len() >= 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit);
    !is_iso_date
}

/// The Luhn check digits a card number carries. A run of digits that fails it is an id.
fn luhn_valid(digits: &str) -> bool {
    let mut sum = 0u32;
    let mut double = false;
    for ch in digits.chars().rev() {
        let Some(mut value) = ch.to_digit(10) else {
            return false;
        };
        if double {
            value *= 2;
            if value > 9 {
                value -= 9;
            }
        }
        sum += value;
        double = !double;
    }
    sum.is_multiple_of(10)
}
