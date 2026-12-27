//! SHA-256, in-crate, and why there is no seam.
//!
//! Verifying a pin needs a digest, and this crate has no dependencies, so the digest is computed
//! here: FIPS 180-4, the standard algorithm, nothing negotiated and nothing substitutable. The full
//! 32-byte digest is written as 64 lowercase hex digits, which is what the reference implementation
//! emits and therefore what a caller's stored pins already hold.
//!
//! # Why the digest is not a seam
//!
//! A caller-supplied digest function would be one line less code and strictly worse. The pin's whole
//! claim is that *these bytes* are the bytes that were vetted, and the identity of a byte string is
//! not the caller's to choose: a seam lets a caller pass a function that returns the pinned digest
//! for any input, and the check then passes on everything while reading exactly like a check that
//! passed on this file. The seam also cannot be replayed against the reference's lock, which was
//! written with this algorithm and no parameter. So the algorithm is fixed, and the vectors in
//! `tests/vectors/` are the proof that it is the standard one.

/// The round constants: the first 32 bits of the fractional parts of the cube roots of the first
/// sixty-four primes.
const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// The initial hash value: the first 32 bits of the fractional parts of the square roots of the
/// first eight primes.
const INITIAL: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// The digest of `bytes`, as 64 lowercase hex digits.
pub fn hex(bytes: &[u8]) -> String {
    let digest = digest(bytes);
    let mut text = String::with_capacity(64);
    for byte in digest {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// The digest of `bytes`.
fn digest(bytes: &[u8]) -> [u8; 32] {
    let mut state = INITIAL;
    let (blocks, rest) = bytes.as_chunks::<64>();
    for block in blocks {
        compress(&mut state, block);
    }

    // Padding: one set bit, zeros, then the message length in bits as a big-endian 64-bit word, in
    // one block when the remainder leaves room for the length and in two when it does not. The
    // remainder is shorter than a block, so the marker bit is always inside the 128-byte buffer and
    // the length word always lands in the last eight bytes of `filled`.
    let mut tail = [0u8; 128];
    tail[..rest.len()].copy_from_slice(rest);
    tail[rest.len()] = 0x80;
    let filled = if rest.len() < 56 { 64 } else { 128 };
    let bits = (bytes.len() as u64).wrapping_mul(8).to_be_bytes();
    tail[filled - 8..filled].copy_from_slice(&bits);
    let (padding, _) = tail[..filled].as_chunks::<64>();
    for block in padding {
        compress(&mut state, block);
    }

    let mut out = [0u8; 32];
    let (words, _) = out.as_chunks_mut::<4>();
    for (chunk, word) in words.iter_mut().zip(state.iter()) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// One block through the compression function.
///
/// Every index is inside a 64-element array by construction: the expansion loop runs `16..64` and
/// reads `index - 15`, `index - 7`, `index - 2` and `index - 16`, all below `index`, and the round
/// loop runs `0..64` over a schedule of 64 words and a table of 64 constants.
fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut schedule = [0u32; 64];
    let (quads, _) = block.as_chunks::<4>();
    for (index, quad) in quads.iter().enumerate() {
        schedule[index] = u32::from_be_bytes(*quad);
    }
    for index in 16..64 {
        let fifteen = schedule[index - 15];
        let two = schedule[index - 2];
        let small_zero = fifteen.rotate_right(7) ^ fifteen.rotate_right(18) ^ (fifteen >> 3);
        let small_one = two.rotate_right(17) ^ two.rotate_right(19) ^ (two >> 10);
        schedule[index] = schedule[index - 16]
            .wrapping_add(small_zero)
            .wrapping_add(schedule[index - 7])
            .wrapping_add(small_one);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for index in 0..64 {
        let big_one = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choose = (e & f) ^ (!e & g);
        let temp_one = h
            .wrapping_add(big_one)
            .wrapping_add(choose)
            .wrapping_add(K[index])
            .wrapping_add(schedule[index]);
        let big_zero = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let temp_two = big_zero.wrapping_add(majority);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp_one);
        d = c;
        c = b;
        b = a;
        a = temp_one.wrapping_add(temp_two);
    }

    for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h].iter()) {
        *slot = slot.wrapping_add(*value);
    }
}

#[cfg(test)]
mod tests {
    use super::hex;

    /// The empty message: the padding path with no remainder at all.
    #[test]
    fn empty_message_matches_fips_180_4() {
        assert_eq!(
            hex(&[]),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    /// Three lengths around the 56-byte boundary, where the length word stops fitting behind the
    /// marker bit and a second block is needed.
    #[test]
    fn boundary_lengths_match_fips_180_4() {
        assert_eq!(
            hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            hex(b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"
        );
    }

    /// A megabyte of one byte exercises the many-block path.
    #[test]
    fn long_message_matches_fips_180_4() {
        let megabyte = vec![b'a'; 1_000_000];
        assert_eq!(
            hex(&megabyte),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }
}
