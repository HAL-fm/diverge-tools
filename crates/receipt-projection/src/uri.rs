//! The absolute-URI shape the contract asks of `id`, `schemaRef`, `activityRef`, `actor` and a
//! reference object.
//!
//! Every one of those fields carries `format: uri` in the contract (`config-subject.schema.json`
//! lines 26, 35, 97; `activity.schema.json` lines 18, 25, 31, 44, 48), and the validator the
//! reference runs has no format checker installed, so all of them accept anything at all
//! (gotcha 7). This crate checks the shape a URI cannot do without: a scheme, a colon, and a
//! non-empty remainder with no whitespace or control character in it.
//!
//! What is checked is the scheme and the absence of characters a URI cannot carry; what is not
//! checked is whether the scheme is registered, whether the authority resolves, or whether the
//! path is normalised. Resolving an IRI is a network's job, and this crate has no network.

/// Whether `text` is an absolute URI: `scheme ":" rest`, where the scheme starts with a letter,
/// continues with letters, digits, `+`, `-` or `.`, and the rest is non-empty and free of
/// whitespace and control characters.
#[must_use]
pub fn is_absolute(text: &str) -> bool {
    let bytes = text.as_bytes();
    let Some(first) = bytes.first() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    let mut cursor = 1;
    loop {
        let Some(byte) = bytes.get(cursor).copied() else {
            return false;
        };
        if byte == b':' {
            break;
        }
        let shaped = byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.');
        if !shaped {
            return false;
        }
        cursor = match cursor.checked_add(1) {
            Some(next) => next,
            None => return false,
        };
    }
    let Some(rest) = text.get(cursor.saturating_add(1)..) else {
        return false;
    };
    // `https://` carries a scheme and no authority at all, which no reader can resolve.
    if matches!(rest.strip_prefix("//"), Some("")) {
        return false;
    }
    !rest.is_empty()
        && !rest
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
}

/// Whether `text` is a URI with the `http` or `https` scheme, which the contract's identity pattern
/// allows a subject identifier to be instead of a uniform name (`config-subject.schema.json`
/// line 12).
#[must_use]
pub fn is_web(text: &str) -> bool {
    let rest = match text.strip_prefix("https://") {
        Some(rest) => rest,
        None => match text.strip_prefix("http://") {
            Some(rest) => rest,
            None => return false,
        },
    };
    !rest.is_empty()
        && !rest
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
}
