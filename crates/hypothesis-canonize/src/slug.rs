//! The file-name stem: one normalisation, and the rule that an empty one is refused.
//!
//! [`slugify`] is the reference's normalisation and nothing else: trim, lowercase, replace every run
//! of characters outside `A-Za-z0-9_-` with one hyphen, then strip leading and trailing hyphens. A
//! character the grammar cannot spell is a separator, which is why a title in a script this grammar
//! does not cover normalises to nothing at all rather than to something lossy.
//!
//! # An empty slug is refused, not invented
//!
//! The reference appended a random suffix when everything was stripped (`research-` plus eight hex
//! digits from a fresh identifier). That made two runs over the same hypothesis disagree about the
//! file it belongs in, so a document could not be regenerated or compared.
//!
//! This crate does not generate one, and it does not derive one from the hypothesis id either: the
//! id is the caller's string, and two different ids can normalise to the same stem (`a b` and
//! `a-b` both give `a-b`), so a derived slug would silently put two hypotheses in one file. A
//! collapse is worse than a refusal because nothing downstream can see that it happened. The
//! refusal is [`crate::Error::EmptySlug`], it names the hypothesis, and the caller who has a title
//! nothing can spell supplies [`crate::CanonizeRequest::with_slug`].
//!
//! [`slugify`] therefore returns the empty string when nothing survives. That is a pure function of
//! its input, which is what the determinism tests pin.

/// Normalise arbitrary text into a lowercase hyphenated slug.
///
/// Returns the empty string when no character survives; the caller decides what that means.
#[must_use]
pub fn slugify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_dash = false;
    for character in text.trim().chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '_' | '-') {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(character.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    // A hyphen the text wrote itself is kept inside the slug but not at its edges, which is what the
    // reference's `strip("-")` did after the substitution.
    out.trim_matches('-').to_owned()
}

/// Whether a string is one file-name stem: non-empty, and only `A-Za-z0-9_-`.
///
/// A slug supplied by the caller is held to this, so it can never name a second path segment or a
/// control character.
#[must_use]
pub fn is_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}
