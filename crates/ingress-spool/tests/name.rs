//! The file name: its shape, its parts, and every part the crate refuses.

mod support;

use ingress_spool::{Instant, NameParts, Refusal};
use support::{parts, parts_with};

/// ported: shim.py::maildir_new_filename, lines 33-37 (measured vector "names" case 1).
#[test]
fn the_name_is_seconds_then_pid_then_microseconds_then_host() {
    assert_eq!(
        parts(1_800_000_000, 123_456, 4242, "mail.example").render(),
        "1800000000.M4242P123456.mail.example"
    );
}

/// ported: shim.py::maildir_new_filename, line 36. The microseconds are an `int` modulo one
/// million, and nothing pads them: 45 renders `P45`, measured.
#[test]
fn the_microsecond_count_is_not_padded() {
    assert_eq!(
        parts(1_800_000_000, 45, 4242, "mail.example").render(),
        "1800000000.M4242P45.mail.example"
    );
}

/// ported: shim.py::maildir_new_filename, line 36 (measured vector "names" case 3). A host may
/// carry dots of its own, so the name has more than four dot-separated parts and a reader cannot
/// count fields from the left without knowing the host is last.
#[test]
fn a_dotted_host_makes_the_name_longer_not_wider() {
    let name = parts(1_800_000_000, 45, 4242, "mx1.mail.example").render();
    assert_eq!(name, "1800000000.M4242P45.mx1.mail.example");
    assert!(name.ends_with(".mx1.mail.example"));
    assert!(name.split('.').count() > 4);
}

/// The suffix is the crate's answer to gotcha 1, and it sits behind the marker `S` the way the
/// process id sits behind `M`, so a suffix and a host that spell the same text cannot collide.
#[test]
fn a_suffix_sits_behind_its_own_marker() {
    let named = parts_with(1_800_000_000, 123_456, 4242, "mail.example", Some("0001"));
    assert_eq!(named.render(), "1800000000.M4242P123456S0001.mail.example");
    let dotted = parts(1_800_000_000, 123_456, 4242, "0001.mail.example");
    assert_eq!(dotted.render(), "1800000000.M4242P123456.0001.mail.example");
    assert_ne!(named.render(), dotted.render());
}

/// The staging name is never the destination name, which is what keeps a half-written file out of
/// a directory a watcher reads even when a caller passes one directory for both steps.
#[test]
fn the_staging_name_is_never_the_destination_name() {
    let fixtures = [
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        parts_with(1_800_000_000, 123_456, 4242, "mail.example", Some("0001")),
        parts(-1, 999_999, 0, "mail.example"),
    ];
    for named in fixtures {
        let destination = named.render();
        let staging = named.staging();
        assert_ne!(staging, destination);
        assert_eq!(staging, format!("{destination}.partial"));
    }
}

/// Two different part tuples never render the same name. This is the property the marker letters
/// buy: `M`, `P` and `S` cannot occur inside the numbers, the suffix carries no delimiter, and the
/// host is last.
#[test]
fn the_rendering_is_injective() {
    let fixtures = [
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        parts(1_800_000_000, 123_456, 4242, "mx1.mail.example"),
        parts(1_800_000_000, 123_456, 4243, "mail.example"),
        parts(1_800_000_000, 123_457, 4242, "mail.example"),
        parts(1_800_000_001, 123_456, 4242, "mail.example"),
        parts(1_800_000_000, 123_456, 4242, "0001.mail.example"),
        parts_with(1_800_000_000, 123_456, 4242, "mail.example", Some("0001")),
        parts_with(1_800_000_000, 123_456, 4242, "mail.example", Some("S0001")),
        parts_with(1_800_000_000, 123_456, 4242, "1.mail.example", Some("0002")),
    ];
    let rendered: Vec<String> = fixtures.iter().map(NameParts::render).collect();
    for (position, name) in rendered.iter().enumerate() {
        for (other_position, other) in rendered.iter().enumerate() {
            if position != other_position {
                assert_ne!(name, other, "fixtures {position} and {other_position}");
            }
        }
    }
}

/// The parts read back as they went in, without a delimiter anywhere.
#[test]
fn the_parts_read_back() {
    let named = parts_with(1_800_000_000, 123_456, 4242, "mail.example", Some("0001"));
    assert_eq!(named.seconds(), 1_800_000_000);
    assert_eq!(named.micros(), 123_456);
    assert_eq!(named.pid(), 4242);
    assert_eq!(named.host(), "mail.example");
    assert_eq!(named.suffix(), Some("0001"));
}

#[test]
fn an_empty_host_is_refused() {
    let refusal = NameParts::new(Instant::at(0, 0).expect("an instant"), 1, "", None)
        .expect_err("an empty host is refused");
    assert_eq!(refusal.code(), "empty_name_part");
}

#[test]
fn a_host_with_a_path_separator_is_refused() {
    for host in ["a/b", "a\\b", "../x"] {
        let refusal = NameParts::new(Instant::at(0, 0).expect("an instant"), 1, host, None)
            .expect_err("a path separator is refused");
        assert_eq!(refusal.code(), "separator_in_name", "host {host}");
    }
}

#[test]
fn a_host_with_whitespace_or_a_control_character_is_refused() {
    for host in ["a b", "a\nb", "a\tb", "a\u{7f}b"] {
        let refusal = NameParts::new(Instant::at(0, 0).expect("an instant"), 1, host, None)
            .expect_err("whitespace is refused in a name");
        assert_eq!(refusal.code(), "control_in_name", "host {host:?}");
    }
}

/// The suffix is not the last part, so the delimiter is refused inside it. The host is last, so it
/// is allowed there: that is the one deviation from gotcha 4's wording, and it is what keeps the
/// reference's dotted hosts legal.
#[test]
fn the_delimiter_is_refused_in_the_suffix_and_allowed_in_the_host() {
    let refusal = NameParts::new(
        Instant::at(0, 0).expect("an instant"),
        1,
        "mail.example",
        Some("a.b"),
    )
    .expect_err("a delimiter in the suffix is refused");
    assert_eq!(refusal.code(), "delimiter_in_name");
    assert!(
        NameParts::new(
            Instant::at(0, 0).expect("an instant"),
            1,
            "mail.example",
            Some("ab")
        )
        .is_ok()
    );
}

#[test]
fn a_suffix_with_a_path_separator_or_a_control_character_is_refused() {
    for suffix in ["a/b", "a\\b", "a b", "a\nb"] {
        let refusal = NameParts::new(
            Instant::at(0, 0).expect("an instant"),
            1,
            "mail.example",
            Some(suffix),
        )
        .expect_err("a separator or a control character is refused in a suffix");
        assert!(
            refusal.code() == "separator_in_name" || refusal.code() == "control_in_name",
            "suffix {suffix:?} earned {}",
            refusal.code()
        );
    }
}

#[test]
fn an_empty_suffix_is_refused() {
    let refusal = NameParts::new(
        Instant::at(0, 0).expect("an instant"),
        1,
        "mail.example",
        Some(""),
    )
    .expect_err("an empty suffix is refused");
    assert_eq!(refusal.code(), "empty_name_part");
}

/// A microsecond count that reaches a second is a different instant, and truncating it would move
/// the name without saying so.
#[test]
fn microseconds_at_one_second_are_refused() {
    for micros in [1_000_000, 1_000_001, u32::MAX] {
        let refusal = Instant::at(0, micros).expect_err("micros are inside a second");
        assert_eq!(refusal.code(), "micros_out_of_range");
    }
    assert!(Instant::at(0, 999_999).is_ok());
}

/// The split of a whole microsecond count is exact integer arithmetic, not a float multiply.
#[test]
fn an_epoch_count_splits_exactly() {
    let instant = Instant::from_epoch_micros(1_800_000_001_234_567).expect("a representable count");
    assert_eq!(instant.seconds(), 1_800_000_001);
    assert_eq!(instant.micros(), 234_567);
    assert_eq!(instant.epoch_micros(), Ok(1_800_000_001_234_567));
}

/// Python's `%` is Euclidean, so a count before the epoch reports a positive sub-second field.
#[test]
fn before_the_epoch_the_sub_second_field_is_positive() {
    let one_microsecond_before = Instant::from_epoch_micros(-1).expect("a representable count");
    assert_eq!(one_microsecond_before.seconds(), -1);
    assert_eq!(one_microsecond_before.micros(), 999_999);
    let exactly = Instant::from_epoch_micros(-1_000_000).expect("a representable count");
    assert_eq!(exactly.seconds(), -1);
    assert_eq!(exactly.micros(), 0);
}

/// No extreme count can wrap into a valid-looking name.
#[test]
fn an_extreme_epoch_count_is_refused() {
    for total in [i128::MAX, i128::MIN] {
        assert_eq!(
            Instant::from_epoch_micros(total).map_err(|refusal| refusal.code()),
            Err("instant_out_of_range")
        );
    }
}

/// An instant at the edge of a 64-bit signed second still names a file: the arithmetic is checked,
/// so nothing wraps and nothing is truncated.
#[test]
fn an_extreme_instant_still_renders() {
    for seconds in [i64::MAX, i64::MIN] {
        let instant = Instant::at(seconds, 999_999).expect("an instant");
        let named = NameParts::new(instant, u32::MAX, "mail.example", None).expect("a name");
        let expected = format!("{seconds}.M4294967295P999999.mail.example");
        assert_eq!(named.render(), expected);
        assert!(instant.epoch_micros().is_ok());
    }
}

/// The round trip from a count to an instant and back is the identity over the whole range, at the
/// edges included.
#[test]
fn the_epoch_count_round_trips_at_the_edges() {
    let per_second = i128::from(Instant::MICROS_PER_SECOND);
    let totals = [
        0,
        1,
        -1,
        1_800_000_000_123_456,
        i128::from(i64::MAX) * per_second + 999_999,
        i128::from(i64::MIN) * per_second,
    ];
    for total in totals {
        let instant = Instant::from_epoch_micros(total).expect("a representable count");
        assert_eq!(instant.epoch_micros(), Ok(total), "total {total}");
    }
}

/// The refusals read as sentences a caller can put in a log line.
#[test]
fn the_refusals_explain_themselves() {
    let refusal = NameParts::new(Instant::at(0, 0).expect("an instant"), 1, "a/b", None)
        .expect_err("a path separator is refused");
    assert!(refusal.to_string().contains("path separator"));
    let case: &dyn std::error::Error = &refusal;
    assert!(case.to_string().starts_with("the host of a name carries"));
    assert_eq!(Refusal::InstantOutOfRange.code(), "instant_out_of_range");
}
