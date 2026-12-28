//! Strict base64, because a public key is published in one form and compared in another.
//!
//! The identity plane publishes a key base64-encoded in a TXT record (a TXT value is text, and the
//! clients that read it expect forty-four characters) and as hex in the well-known document. The
//! resolver accepts either and answers in lowercase hex, so both directions live here.
//!
//! The decoder is deliberately stricter than most: the standard alphabet only, padding required,
//! padding only in the final two positions, nothing after the padding, and the unused trailing bits
//! of the last group must be zero. A value that differs from its canonical encoding in any of those
//! ways is a *different string for the same key*, and a gate that accepted both could never say
//! whether two published documents agree.

use crate::error::Error;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode bytes as standard base64 with padding.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let first = group.first().copied().unwrap_or(0);
        let second = group.get(1).copied().unwrap_or(0);
        let third = group.get(2).copied().unwrap_or(0);
        let value = (u32::from(first) << 16) | (u32::from(second) << 8) | u32::from(third);
        for index in 0..4 {
            let shift = 18 - index * 6;
            let sextet = (value >> shift) & 0x3f;
            out.push(char::from(
                ALPHABET.get(sextet as usize).copied().unwrap_or(b'A'),
            ));
        }
    }
    let padding = (3 - bytes.len() % 3) % 3;
    for _ in 0..padding {
        out.pop();
    }
    for _ in 0..padding {
        out.push('=');
    }
    out
}

/// Decode strict standard base64.
///
/// # Errors
///
/// [`Error::InvalidBase64`] for a length that is not a multiple of four, a character outside the
/// alphabet, padding anywhere but the final two positions, data after padding, or a final group
/// whose unused bits are not zero.
pub fn decode(text: &str) -> Result<Vec<u8>, Error> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if !bytes.len().is_multiple_of(4) {
        return Err(refuse("length is not a multiple of four"));
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let mut buffer: u32 = 0;
    let mut bits: u8 = 0;
    let mut padding = 0_usize;
    for (index, byte) in bytes.iter().copied().enumerate() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                if index + 2 < bytes.len() {
                    return Err(refuse("padding before the final two positions"));
                }
                padding += 1;
                continue;
            }
            _ => return Err(refuse("character outside the standard alphabet")),
        };
        if padding > 0 {
            return Err(refuse("data after padding"));
        }
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1_u32 << bits) - 1;
        }
    }
    if padding > 2 {
        return Err(refuse("more than two padding characters"));
    }
    if buffer != 0 {
        return Err(refuse("unused trailing bits are not zero"));
    }
    Ok(out)
}

fn refuse(detail: &str) -> Error {
    Error::InvalidBase64 {
        detail: detail.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    const HEX: &str = "9e6a0087d01a9e17a7b8b7ef98428d13d437517d4a1127b990fba9b85707efa2";
    const B64: &str = "nmoAh9AanhenuLfvmEKNE9Q3UX1KESe5kPupuFcH76I=";

    fn bytes() -> Vec<u8> {
        (0..32)
            .map(|index| u8::try_from(index * 7).unwrap_or(0))
            .collect()
    }

    #[test]
    fn encoding_a_key_matches_the_reference() {
        let raw: Vec<u8> = (0..HEX.len() / 2)
            .filter_map(|index| u8::from_str_radix(HEX.get(index * 2..index * 2 + 2)?, 16).ok())
            .collect();
        assert_eq!(encode(&raw), B64);
        assert_eq!(decode(B64).expect("strict base64"), raw);
    }

    #[test]
    fn padding_is_a_function_of_the_length() {
        assert_eq!(encode(b""), "");
        assert_eq!(encode(b"f"), "Zg==");
        assert_eq!(encode(b"fo"), "Zm8=");
        assert_eq!(encode(b"foo"), "Zm9v");
        assert_eq!(
            encode(&bytes()),
            "AAcOFRwjKjE4P0ZNVFtiaXB3foWMk5qhqK+2vcTL0tk="
        );
    }

    #[test]
    fn what_is_not_strict_base64_is_refused() {
        for text in [
            "Zg=", "Zg===", "Z g==", "Zg==Zg==", "Z===", "Zg==\n", "*g==", "Zg", "-_8=",
        ] {
            let refused = decode(text).expect_err("not strict base64");
            assert_eq!(refused.code(), "invalid-base64", "{text}");
        }
    }

    #[test]
    fn a_non_canonical_final_group_is_refused() {
        // "Zh==" decodes to the same byte as "Zg==" only when the unused bits are ignored.
        let refused = decode("Zh==").expect_err("non-canonical trailing bits");
        assert_eq!(refused.code(), "invalid-base64");
    }
}
