//! Normalisation vectors, every one reproduced from the reference `normalise` (L77-89).
//!
//! Each entry is `(raw path, template)`. The raw path is the label: it is what the edge saw. The
//! non-ASCII entries are written as escapes so this file stays ASCII, and the escape is decoded by
//! Rust before the function sees it.

use request_template_classify::normalise;

/// Every normalisation vector.
const VECTORS: [(&str, &str); 27] = [
    // The empty template becomes `/`.
    ("/", "/"),
    ("", "/"),
    // The query is split off at the first `?`, and everything after it goes.
    ("?x=1", "/"),
    ("/a?b=c?d", "/a"),
    // Two or more slashes collapse to one, and a path of nothing but slashes is `/`.
    ("/a//b///c", "/a/b/c"),
    ("//", "/"),
    // One percent-decode: a second pass would decode `%252e` again, and it does not.
    ("/%2e%2e/etc/passwd", "/../etc/passwd"),
    ("/%252e%252e/", "/%{n}e%{n}e/"),
    // Digit runs, hex runs and token runs, in that order.
    ("/users/12345/profile", "/users/{n}/profile"),
    ("/abcdef12", "/{hex}"),
    ("/abcdef1", "/abcdef{n}"),
    ("/ABCDEF12/x", "/{hex}/x"),
    ("/zzzzzzzzzzzzzzzzzzzzzzzz", "/{tok}"),
    ("/zzzzzzzzzzzzzzzzzzzzzzz", "/zzzzzzzzzzzzzzzzzzzzzzz"),
    ("/deadbeef1234", "/{hex}"),
    ("/file123abc", "/file{n}abc"),
    // A decoded slash is a slash, and then the collapse sees it.
    ("/%2F%2Fdouble", "/double"),
    ("/a%2F%2Fb", "/a/b"),
    // A multi-byte character round-trips through the decode.
    ("/caf%C3%A9", "/caf\u{e9}"),
    // An escape that is not two hex digits is left exactly as it was.
    ("/%zz", "/%zz"),
    // A plus sign is a plus sign: the reference decoded with the path decoder, not the query one.
    ("/a+b", "/a+b"),
    ("/a%2Bb", "/a+b"),
    // A decoded NUL survives as a NUL byte.
    ("/%00", "/\u{0}"),
    // Unicode decimal digits are digits: `\d`, not `[0-9]`. Arabic-Indic, then fullwidth.
    ("/\u{661}\u{662}", "/{n}"),
    ("/\u{ff11}\u{ff12}", "/{n}"),
    // A fragment is not a query, so it is part of the path.
    ("/ok#../../x", "/ok#../../x"),
    // A version segment in a versioned API path.
    ("/<svc>/client/v3/login", "/<svc>/client/v{n}/login"),
];

#[test]
fn normalise_vectors_match_the_reference() {
    for (raw, expected) in VECTORS {
        let actual = normalise(raw);
        assert_eq!(actual, expected, "normalise({raw:?})");
    }
}

#[test]
fn a_token_run_of_twenty_four_collapses_and_twenty_three_does_not() {
    // The boundary is the whole point of the run-length rules, and the two vectors above sit on it.
    let twenty_four = format!("/{}", "z".repeat(24));
    let twenty_three = format!("/{}", "z".repeat(23));
    assert_eq!(normalise(&twenty_four), "/{tok}");
    assert_eq!(normalise(&twenty_three), twenty_three);
}

#[test]
fn a_hex_run_of_eight_collapses_and_seven_does_not() {
    assert_eq!(normalise("/abcdef12"), "/{hex}");
    assert_eq!(normalise("/abcdef1"), "/abcdef{n}");
}

#[test]
fn an_empty_template_becomes_a_slash() {
    // The reference's `return path or "/"` (L89). The edge-side pass that consumes the same table
    // does not do this, and `tests/gotchas.rs` records the difference.
    assert_eq!(normalise(""), "/");
    assert_eq!(normalise("?x=1"), "/");
}
