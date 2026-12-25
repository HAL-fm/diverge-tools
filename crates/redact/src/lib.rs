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
//! * **Phone numbers.** The reference pattern matched any long digit run, every IPv4 address and
//!   version string, and left the leading `+` of an international number in the clear. The candidate
//!   is now bounded to phone-shaped groups (at most five digits each, one-character separators), so
//!   an unrelated number beside a phone number cannot be merged into one span, and validated: 7–15
//!   digits, and not a dotted quad, semver or date. Dotted numbers stay masked.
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

        // Every field is either absent or the type the catalog names. A field of the wrong type is a
        // refusal, not a default: silently dropping `sensitive_keys` turns redaction off while the
        // operator believes it is on, which is worse than not loading at all.
        let patterns = match object.get("patterns") {
            None | Some(Value::Null) => Vec::new(),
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
            None | Some(Value::Null) => MaskStyle::Full,
            Some(Value::String(name)) => MaskStyle::parse(name)
                .ok_or_else(|| Error::new(format!("unknown mask_style '{name}'")))?,
            Some(other) => {
                return Err(Error::new(format!(
                    "catalog `mask_style` must be a string, found {other}"
                )));
            }
        };
        let containers = match object.get("sensitive_key_containers") {
            None | Some(Value::Null) => ContainerPolicy::Mask,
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
        let literals = string_array(object, "literals")?;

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
        None | Some(Value::Null) => Ok(Vec::new()),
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
            current = self.apply_pattern(name, regex, &current, redacted);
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
                // A refused candidate must not hide what it straddles: resume one character into it,
                // so a real match that the loose span swallowed is found on the next pass.
                None => cursor = next_boundary(text, found.start() + 1),
            }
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

/// A regex cannot count digits, tell a phone number from a version string, or know that
/// `2001:db8::1` is one address: it reports a prefix of it.
///
/// So every candidate is refined here before it is accepted. A refused candidate returns `None` and
/// the scan resumes inside it; an accepted one returns the exact span to replace, which is not always
/// the span the regex reported (a sentence-final full stop is not part of an address).
fn refine(name: &str, text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let candidate = &text[start..end];
    match name {
        "phone" => {
            // A candidate that begins immediately after a digit is a fragment of a longer number,
            // not a number: after a refused date or id, the scan resumes inside it, and the tail must
            // not come back as a match.
            let mid_number = text[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_digit());
            (!mid_number && looks_like_phone(candidate)).then_some((start, end))
        }
        "ipv6" => {
            // A trailing `.` ends a sentence; a trailing `:` may be part of `fe80::`.
            let trimmed = candidate.trim_end_matches('.');
            if trimmed.is_empty() {
                return None;
            }
            trimmed
                .parse::<Ipv6Addr>()
                .ok()
                .map(|_| (start, start + trimmed.len()))
        }
        // An operator's own pattern is theirs to get right.
        _ => Some((start, end)),
    }
}

/// The next character boundary at or after `from`, so a resumed scan never splits a character.
fn next_boundary(text: &str, from: usize) -> usize {
    let mut index = from.min(text.len());
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

fn looks_like_phone(candidate: &str) -> bool {
    let digits = candidate.chars().filter(char::is_ascii_digit).count();
    if !(7..=15).contains(&digits) {
        // A bare digit run is an id, a build number or a timestamp far more often than a phone.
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
    // Three or more groups that could be a version (`1.2.3`, `1.2.3.4.5`) rather than a phone: a
    // phone's last group is four digits, a version's is not.
    if groups.len() >= 3 && all_short && digits <= 6 {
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
