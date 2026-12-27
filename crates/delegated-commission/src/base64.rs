//! Standard base64, decoded strictly.
//!
//! Public keys and signatures arrive as base64 text, so this crate has to decode them and has to do
//! it without a dependency. The decoder accepts the standard alphabet, requires padding to a
//! multiple of four characters, requires the unused trailing bits to be zero, and refuses anything
//! else. A missing dependency is not a reason for a lenient decoder: an invalid key is a
//! configuration error, and an invalid signature is not a signature.
//!
//! The reference decodes with its language's lenient decoder, which ignores some characters and
//! accepts non-canonical trailing bits. Being stricter can only refuse; it can never accept a
//! signature the reference would not.

/// Decode standard base64, or `None` when the text is not canonical standard base64.
///
/// Empty input is refused: an empty signature is no signature, and an empty key is no key. Callers
/// that have to tell those apart do so before calling, and report the empty case as what it is.
#[must_use]
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let (quads, remainder) = bytes.as_chunks::<4>();
    if !remainder.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(quads.len().checked_mul(3)?);
    for (index, quad) in quads.iter().enumerate() {
        let is_last = index + 1 == quads.len();
        let [first, second, third, fourth] = quad;
        let padding = if *fourth == b'=' {
            if *third == b'=' { 2 } else { 1 }
        } else {
            0
        };
        if padding > 0 && !is_last {
            return None;
        }
        let v0 = value_of(*first)?;
        let v1 = value_of(*second)?;
        let v2 = if padding < 2 { value_of(*third)? } else { 0 };
        let v3 = if padding == 0 { value_of(*fourth)? } else { 0 };
        // The bits a final partial quantum does not use must be zero, or two different texts would
        // decode to the same bytes.
        if padding == 1 && v2 & 0b11 != 0 {
            return None;
        }
        if padding == 2 && v1 & 0b1111 != 0 {
            return None;
        }
        out.push((v0 << 2) | (v1 >> 4));
        if padding < 2 {
            out.push((v1 << 4) | (v2 >> 2));
        }
        if padding == 0 {
            out.push((v2 << 6) | v3);
        }
    }
    Some(out)
}

/// Encode bytes as standard base64 with padding.
///
/// Present so a deployment can write a key into its own configuration in the form [`decode`]
/// accepts; nothing in a decision encodes anything.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3).saturating_mul(4));
    for chunk in bytes.chunks(3) {
        let [first, second, third] = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let quantum = (u32::from(first) << 16) | (u32::from(second) << 8) | u32::from(third);
        let text = [
            // Each index is masked to six bits, so the widening to `usize` cannot truncate.
            ALPHABET[((quantum >> 18) & 0x3f) as usize],
            ALPHABET[((quantum >> 12) & 0x3f) as usize],
            ALPHABET[((quantum >> 6) & 0x3f) as usize],
            ALPHABET[(quantum & 0x3f) as usize],
        ];
        let keep = chunk.len() + 1;
        for character in text.iter().take(keep) {
            out.push(char::from(*character));
        }
        for _ in keep..4 {
            out.push('=');
        }
    }
    out
}

/// The sextet a character stands for, or `None` when it is not in the standard alphabet.
const fn value_of(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn decodes_padded_text() {
        assert_eq!(decode("aGk="), Some(b"hi".to_vec()));
        assert_eq!(decode("aGVsbG8="), Some(b"hello".to_vec()));
        assert_eq!(decode("aGVsbG8h"), Some(b"hello!".to_vec()));
    }

    #[test]
    fn refuses_what_is_not_canonical() {
        assert_eq!(decode(""), None);
        assert_eq!(decode("aGk"), None);
        assert_eq!(decode("a Gk="), None);
        assert_eq!(decode("aGk=aGk="), None);
        assert_eq!(decode("aG=k"), None);
        assert_eq!(decode("aGk."), None);
        // Non-zero trailing bits: "aGk" with the last sextet changed.
        assert_eq!(decode("aGl="), None);
        assert_eq!(decode("aB=="), None);
    }
}
