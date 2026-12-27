//! Classification vectors, every one reproduced from the reference `classify` (L92-115).
//!
//! Each case carries the raw path it came from, so the vector pins the pair: the template the
//! normaliser produces, and the verdict that template gets. The lists are supplied by the caller
//! (`tests/support/mod.rs`), never by the crate.
//!
//! # Shape note on names
//!
//! The reference vectors carried third-party names -- scanner user agents, a session namespace that
//! belongs to a messaging product, and a search server's path in the sensitive list. They are
//! replaced by neutral entries of the same shape (`scan-agent`, `svc/client/.../login`, `search/`);
//! what is pinned is the property, not the literal.

mod support;

use request_template_classify::{
    Class, ClassifyError, Reason, Statuses, UserAgents, classify, normalise,
};
use support::{rules, verdict};

/// What a case expects.
enum Expected {
    /// A verdict from the class, reason and confidence in hundredths.
    Verdict(Class, Reason, u16),
    /// A refusal, by its stable code. Only a malformed input can produce one.
    Refused(&'static str),
}

/// One classification vector.
struct Case {
    /// The path as the edge saw it.
    raw: &'static str,
    /// The template [`normalise`] makes of it, which is what [`classify`] is given.
    template: &'static str,
    /// The observed status keys and counts.
    statuses: &'static [(&'static str, i64)],
    /// The observed user agents for this template, as the caller grouped them.
    user_agents: &'static [&'static str],
    /// The expected outcome.
    expected: Expected,
}

/// Every classification vector.
fn cases() -> Vec<Case> {
    use Class::{Access, AuthProbe, Error, Injection, Noise, Recon, Tooling, Unknown};
    use Reason::{
        AuthEndpoint, ErrorResponse, InjectionMarker, InternalClient, Routine, ScannerUa,
        SensitivePath, Unclassified,
    };
    vec![
        // --- routine paths ---------------------------------------------------------------
        // `/` with a real, successful status is the weak routine rule.
        Case {
            raw: "/",
            template: "/",
            statuses: &[("200", 1)],
            user_agents: &[],
            expected: Expected::Verdict(Access, Routine, 85),
        },
        // A well-known path is routine even when it 404s, and even for a scanner.
        Case {
            raw: "/.well-known/security.txt",
            template: "/.well-known/security.txt",
            statuses: &[("404", 3)],
            user_agents: &["scan-agent/2.1"],
            expected: Expected::Verdict(Access, Routine, 90),
        },
        // The bare prefix is not the published path: it needs the trailing slash.
        Case {
            raw: "/.well-known",
            template: "/.well-known",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        Case {
            raw: "/.well-known/",
            template: "/.well-known/",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Access, Routine, 90),
        },
        // Routine beats an all-5xx status set.
        Case {
            raw: "/robots.txt",
            template: "/robots.txt",
            statuses: &[("500", 3)],
            user_agents: &[],
            expected: Expected::Verdict(Access, Routine, 90),
        },
        // Case matters: the routine list is exact.
        Case {
            raw: "/Robots.txt",
            template: "/Robots.txt",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        Case {
            raw: "/favicon.ico",
            template: "/favicon.ico",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Access, Routine, 90),
        },
        Case {
            raw: "/index.html",
            template: "/index.html",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Access, Routine, 90),
        },
        Case {
            raw: "/sitemap.xml",
            template: "/sitemap.xml",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Access, Routine, 90),
        },
        // --- the deployment's own automation ---------------------------------------------
        Case {
            raw: "/svc/internal/ping",
            template: "/svc/internal/ping",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Noise, InternalClient, 95),
        },
        // Exact, so a trailing slash is a different template.
        Case {
            raw: "/svc/internal/ping/",
            template: "/svc/internal/ping/",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // Noise beats every later rule, including a 5xx and a scanner.
        Case {
            raw: "/svc/internal/ping",
            template: "/svc/internal/ping",
            statuses: &[("500", 1)],
            user_agents: &["scan-agent/2.1"],
            expected: Expected::Verdict(Noise, InternalClient, 95),
        },
        // --- traversal and injection ------------------------------------------------------
        Case {
            raw: "/../../etc/passwd",
            template: "/../../etc/passwd",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Injection, InjectionMarker, 90),
        },
        // `..` alone carries none of the markers: the reference needed `../`.
        Case {
            raw: "/x/..",
            template: "/x/..",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // A backslash form is not the marker either.
        Case {
            raw: "/x/..%5Cy",
            template: "/x/..\\y",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // A decoded NUL is a NUL byte, not the text `%00` the marker looks for.
        Case {
            raw: "/x%00y",
            template: "/x\u{0}y",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // The marker after one decode, in the plus form the pattern allowed.
        Case {
            raw: "/s/union+select",
            template: "/s/union+select",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Injection, InjectionMarker, 90),
        },
        // An SQL comment between the words is not the marker.
        Case {
            raw: "/UNION/**/SELECT",
            template: "/UNION/**/SELECT",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // Normalisation turned `1` into `{n}` and erased the marker: `/or 1=1` arrives here.
        Case {
            raw: "/or 1=1",
            template: "/or {n}={n}",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        Case {
            raw: "/x/<script>",
            template: "/x/<script>",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Injection, InjectionMarker, 90),
        },
        // A function call whose argument was a digit is still a function call.
        Case {
            raw: "/SLEEP(5)",
            template: "/SLEEP({n})",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Injection, InjectionMarker, 90),
        },
        // Injection beats a sensitive path, an auth surface and a scanner.
        Case {
            raw: "/s/union+select",
            template: "/s/union+select",
            statuses: &[("500", 1)],
            user_agents: &["scan-agent/2.1"],
            expected: Expected::Verdict(Injection, InjectionMarker, 90),
        },
        // --- recon -----------------------------------------------------------------------
        Case {
            raw: "/.env",
            template: "/.env",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Recon, SensitivePath, 90),
        },
        Case {
            raw: "/foo.php",
            template: "/foo.php",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Recon, SensitivePath, 90),
        },
        // The suffix is anchored at the end.
        Case {
            raw: "/x.zip.txt",
            template: "/x.zip.txt",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // A prefix that ends in a slash matches with the slash and not without it.
        Case {
            raw: "/search/",
            template: "/search/",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Recon, SensitivePath, 90),
        },
        Case {
            raw: "/search",
            template: "/search",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // Sensitive beats auth, and beats a scanner.
        Case {
            raw: "/.env",
            template: "/.env",
            statuses: &[],
            user_agents: &["scan-agent/2.1"],
            expected: Expected::Verdict(Recon, SensitivePath, 90),
        },
        // --- auth ------------------------------------------------------------------------
        Case {
            raw: "/login",
            template: "/login",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(AuthProbe, AuthEndpoint, 75),
        },
        Case {
            raw: "/admin",
            template: "/admin",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(AuthProbe, AuthEndpoint, 75),
        },
        Case {
            raw: "/admin/",
            template: "/admin/",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(AuthProbe, AuthEndpoint, 75),
        },
        // The admin segment is anchored: a path under it is not itself an admin surface.
        Case {
            raw: "/admin/login",
            template: "/admin/login",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // A prefix rule, so anything after it still matches.
        Case {
            raw: "/authentic",
            template: "/authentic",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(AuthProbe, AuthEndpoint, 75),
        },
        // A versioned session path, from the caller's nested rule.
        Case {
            raw: "/svc/client/v3/login",
            template: "/svc/client/v{n}/login",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(AuthProbe, AuthEndpoint, 75),
        },
        // The nested rule needs exactly one segment between the namespace and the login.
        Case {
            raw: "/svc/client/login",
            template: "/svc/client/login",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // Recon beats auth: the suffix rule is checked first.
        Case {
            raw: "/login.php",
            template: "/login.php",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Recon, SensitivePath, 90),
        },
        // Auth beats a scanner.
        Case {
            raw: "/login",
            template: "/login",
            statuses: &[],
            user_agents: &["scan-agent/2.1"],
            expected: Expected::Verdict(AuthProbe, AuthEndpoint, 75),
        },
        // --- tooling ---------------------------------------------------------------------
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[],
            user_agents: &["scan-agent/2.1"],
            expected: Expected::Verdict(Tooling, ScannerUa, 80),
        },
        // Case-insensitive.
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[],
            user_agents: &["SCAN-AGENT/2.1"],
            expected: Expected::Verdict(Tooling, ScannerUa, 80),
        },
        // A substring, so the name inside a longer word still counts.
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[],
            user_agents: &["not-a-scan-agent-thing/0"],
            expected: Expected::Verdict(Tooling, ScannerUa, 80),
        },
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[],
            user_agents: &["probe-bot/1"],
            expected: Expected::Verdict(Tooling, ScannerUa, 80),
        },
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[],
            user_agents: &["curl/8.5.0"],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // --- error -----------------------------------------------------------------------
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[("500", 1), ("502", 2)],
            user_agents: &[],
            expected: Expected::Verdict(Error, ErrorResponse, 80),
        },
        // One 2xx in the set and it is not an error.
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[("500", 1), ("200", 2)],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[("404", 2)],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // All counts are zero, so the total becomes one and nothing equals it.
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[("500", 0)],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // The key is matched by prefix: `"5"` is a 5xx.
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[("5", 1)],
            user_agents: &[],
            expected: Expected::Verdict(Error, ErrorResponse, 80),
        },
        // ... and `"0500"` is not.
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[("0500", 1)],
            user_agents: &[],
            expected: Expected::Verdict(Unknown, Unclassified, 0),
        },
        // Error beats the weak routine rule: `/` with nothing but 500s is an error.
        Case {
            raw: "/",
            template: "/",
            statuses: &[("500", 1)],
            user_agents: &[],
            expected: Expected::Verdict(Error, ErrorResponse, 80),
        },
        // A negative count changed the reference's verdict; here it is refused. See
        // `tests/gotchas.rs` for the reference's answer on the record.
        Case {
            raw: "/x",
            template: "/x",
            statuses: &[("500", 1), ("200", -1)],
            user_agents: &[],
            expected: Expected::Refused("negative_count"),
        },
    ]
}

#[test]
fn classify_vectors_match_the_reference() {
    let rules = rules();
    for case in cases() {
        assert_eq!(
            normalise(case.raw),
            case.template,
            "the template for raw path {:?}",
            case.raw
        );
        let mut statuses = Statuses::new();
        let inserted = case
            .statuses
            .iter()
            .try_for_each(|(key, count)| statuses.insert(key, *count));
        match case.expected {
            Expected::Refused(code) => {
                let error = inserted.expect_err("the count is refused before classification");
                assert_eq!(error.code(), code, "the code for raw path {:?}", case.raw);
            }
            Expected::Verdict(class, reason, hundredths) => {
                inserted.expect("the counts are well formed");
                let user_agents = UserAgents::of(case.user_agents.iter().copied());
                let actual = classify(case.template, &statuses, &user_agents, &rules)
                    .expect("the counts do not overflow");
                assert_eq!(
                    actual,
                    verdict(class, reason, hundredths),
                    "classify({:?}) from raw path {:?}",
                    case.template,
                    case.raw
                );
            }
        }
    }
}

#[test]
fn unknown_is_a_class_and_never_an_error() {
    let outcome = classify(
        "/nothing/here",
        &Statuses::new(),
        &UserAgents::new(),
        &rules(),
    );
    let verdict = outcome.expect("an unclassifiable template is still an answer");
    assert_eq!(verdict.class, Class::Unknown);
    assert_eq!(verdict.reason, Reason::Unclassified);
    assert_eq!(verdict.confidence.hundredths(), 0);
    assert_eq!(verdict.confidence.to_string(), "0.00");
}

#[test]
fn a_status_count_can_be_added_to_and_is_summed() {
    let mut statuses = Statuses::new();
    statuses.insert("500", 1).expect("a count");
    statuses.insert("500", 2).expect("another of the same key");
    assert_eq!(statuses.get("500"), Some(3));
    assert_eq!(statuses.len(), 1);
    assert!(!statuses.is_empty());
    let observed: Vec<(&str, u64)> = statuses.iter().collect();
    assert_eq!(observed, vec![("500", 3)]);
}

#[test]
fn a_refused_insert_leaves_the_counts_alone() {
    // The refusal happens before anything is written, so a malformed record cannot half-apply.
    let mut statuses = Statuses::new();
    statuses.insert("500", 1).expect("a count");
    let refused: Result<(), ClassifyError> = statuses.insert("200", -1);
    assert_eq!(
        refused.expect_err("a negative count is refused").code(),
        "negative_count"
    );
    assert_eq!(statuses.len(), 1);
}

#[test]
fn a_confidence_above_one_is_refused() {
    assert!(request_template_classify::Confidence::from_hundredths(101).is_none());
    assert!(request_template_classify::Confidence::from_hundredths(100).is_some());
}
