//! `redact` — sensitive-data redaction for text and nested payloads.
//!
//! Port of the estate's redaction engine (`woodway/security/redactor.py`,
//! `woodway/security/scrubber.py`, catalog `config/redaction_patterns.json`). Three signals decide a
//! redaction, and they are deliberately independent:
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
//!   is now validated: 7–15 digits, at least one separator or a leading `+`, and not a dotted quad,
//!   version or date.
//! * **IPv6.** The reference had no IPv6 pattern, so an address was pure PII leakage. Added, with
//!   validation that rejects clock times and MAC addresses, which are hex groups too.
//! * **Quoted secrets.** The reference could not see `password="…"` in free text at all — only in a
//!   dictionary, by key name. `key_value_secret` now covers both quoted and bare forms in text.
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

use regex::Regex;
use serde_json::Map;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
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

        let mut patterns = Vec::new();
        if let Some(entries) = object.get("patterns").and_then(Value::as_object) {
            for (name, spec) in entries {
                let regex = match spec {
                    Value::String(regex) => regex.clone(),
                    Value::Object(inner) => inner
                        .get("regex")
                        .and_then(Value::as_str)
                        .ok_or_else(|| Error::new(format!("pattern '{name}' has no `regex`")))?
                        .to_owned(),
                    other => {
                        return Err(Error::new(format!(
                            "pattern '{name}' must be a string or an object, found {other}"
                        )));
                    }
                };
                patterns.push((name.clone(), regex));
            }
        }

        let mask_style = match object.get("mask_style").and_then(Value::as_str) {
            None => MaskStyle::Full,
            Some(name) => MaskStyle::parse(name)
                .ok_or_else(|| Error::new(format!("unknown mask_style '{name}'")))?,
        };
        let containers = match object
            .get("sensitive_key_containers")
            .and_then(Value::as_str)
        {
            None => ContainerPolicy::Mask,
            Some(name) => ContainerPolicy::parse(name)
                .ok_or_else(|| Error::new(format!("unknown sensitive_key_containers '{name}'")))?,
        };
        let sensitive_keys = object
            .get("sensitive_keys")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_lowercase)
            .collect();
        let literals = object
            .get("literals")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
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
            let compiled_regex = Regex::new(regex)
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
        let compiled = Regex::new(regex)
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
        let mut last = 0;
        for found in regex.find_iter(text) {
            if !accept(name, found.as_str()) {
                continue;
            }
            out.push_str(&text[last..found.start()]);
            out.push_str(&self.mask(name, found.as_str()));
            last = found.end();
            redacted.push(name.to_owned());
        }
        if last == 0 {
            return text.to_owned();
        }
        out.push_str(&text[last..]);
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

/// A regex cannot count digits or tell a phone number from a version string, so a candidate match is
/// checked here before it is accepted. An unknown pattern name is accepted as it matches.
fn accept(name: &str, matched: &str) -> bool {
    match name {
        "phone" => looks_like_phone(matched),
        "ipv6" => looks_like_ipv6(matched),
        _ => true,
    }
}

fn looks_like_phone(matched: &str) -> bool {
    let digits = matched.chars().filter(char::is_ascii_digit).count();
    if !(7..=15).contains(&digits) {
        return false;
    }
    let international = matched.trim_start().starts_with('+');
    let separated = matched.chars().any(|c| matches!(c, ' ' | '-' | '(' | ')'));
    if !separated && !international {
        // A bare digit run is an id, a build number or a timestamp far more often than a phone.
        return false;
    }
    if matched.matches('.').count() >= 2 {
        // Dotted quads and version strings are not phone numbers.
        return false;
    }
    let bytes = matched.as_bytes();
    let iso_date = bytes.len() == 10 && bytes[4] == b'-' && bytes[7] == b'-';
    let slash_date = bytes.len() == 10 && bytes[2] == b'/' && bytes[5] == b'/';
    !(iso_date || slash_date)
}

fn looks_like_ipv6(matched: &str) -> bool {
    if matched.matches(':').count() < 2 {
        return false;
    }
    if matched.matches("::").count() > 1 {
        return false;
    }
    let groups: Vec<&str> = matched.split(':').collect();
    // A clock time is three two-digit decimal groups; a MAC address is six two-digit hex groups.
    let all_digits = matched.chars().all(|c| c.is_ascii_digit() || c == ':');
    if all_digits && groups.len() == 3 && groups.iter().all(|g| g.len() == 2) {
        return false;
    }
    let all_short = groups
        .iter()
        .all(|g| g.len() == 2 && g.chars().all(|c| c.is_ascii_hexdigit()));
    !(all_short && groups.len() == 6)
}
