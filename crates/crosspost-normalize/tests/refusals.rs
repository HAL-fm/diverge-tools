//! Every way a table, a post or one target can be refused, and the code a caller routes on.
//!
//! A table-level refusal produces no dispatch at all; a target-level refusal is one plan among
//! others and leaves the rest of the set alone. Each test here names which of the two it expects.

use std::collections::BTreeMap;

use naming_profile::{Profile, RoleBinding};
use post_model::{Contract, Post, PostKind, Rules, Status, Submission};

use crosspost_normalize::{
    Capability, Error, MemoryCapabilities, Normalizer, Overflow, Requirement, SUBJECT_ROLE,
    SourceError, Table,
};

const AT: &str = "2026-12-26T10:00:00Z";
const NEWS: &str = "urn:example:chat.example:channel:news";
const FEED: &str = "urn:example:feed.example:timeline:main";
const MIRROR: &str = "urn:example:mirror.example:channel:archive";

fn normalizer() -> Normalizer {
    Normalizer::for_estate("example").expect("the default profile declares subject")
}

fn rules() -> Rules {
    Rules::new(
        Profile::default_profile_for_estate("example").expect("an estate name"),
        Contract::default(),
    )
    .expect("the default profile declares subject")
}

fn post() -> Post {
    Post::new(
        &rules(),
        "forum.example",
        "abc123",
        PostKind::Announcement,
        "A body that fits everywhere it is offered.",
        AT,
    )
    .expect("a well-formed post")
}

fn submission() -> Submission {
    Submission::new(&rules(), post(), Vec::new()).expect("a submission with no outcomes yet")
}

/// A submission assembled without being validated, so a test can carry a post the gate would
/// refuse. The gate being tested is this crate's, not `Submission`'s.
fn unvalidated(submission_post: Post) -> Submission {
    Submission {
        schema: rules().contract().submission_schema.clone(),
        post: submission_post,
        targets: Vec::new(),
        status: Status::Pending,
        submitted_at: None,
    }
}

#[test]
fn every_table_refusal_has_a_stable_code() {
    let cases: Vec<(Error, &str)> = vec![
        (Error::MissingField("target"), "missing_field"),
        (
            Error::Malformed {
                field: "max_body_chars",
                detail: "a limit of zero".to_owned(),
            },
            "malformed",
        ),
        (Error::DuplicateTarget(NEWS.to_owned()), "duplicate_target"),
        (Error::EmptyTable, "empty_table"),
        (
            Error::InvalidIdentifier {
                role: SUBJECT_ROLE.to_owned(),
                token: "diverge:participant:ada".to_owned(),
                detail: "it carries another role".to_owned(),
            },
            "invalid_identifier",
        ),
        (
            Error::UndeclaredRole(SUBJECT_ROLE.to_owned()),
            "undeclared_role",
        ),
        (Error::InvalidPost("body"), "invalid_post"),
        (
            Error::Source(SourceError::new("the table export is being rewritten")),
            "source_failure",
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(error.code(), expected, "{error:?}");
        assert!(!error.to_string().is_empty());
    }
}

#[test]
fn a_blank_target_is_a_missing_field() {
    let error = Table::new(vec![Capability::new("   ")], &normalizer())
        .expect_err("a blank target names nothing");
    assert_eq!(error, Error::MissingField("target"));
}

#[test]
fn a_target_outside_the_vocabulary_is_refused() {
    for target in [
        // Another estate's root: a target should say whose estate it belongs to.
        "urn:elsewhere:chat.example:channel:news",
        // The subject shape, but with no kind segment.
        "urn:example:channel:news",
    ] {
        let error = Table::new(vec![Capability::new(target)], &normalizer())
            .expect_err("a target the profile cannot classify");
        assert_eq!(error.code(), "invalid_identifier", "{target:?}");
    }
}

#[test]
fn a_target_listed_twice_is_refused() {
    let error = Table::new(
        vec![Capability::new(NEWS), Capability::new(NEWS).limited_to(80)],
        &normalizer(),
    )
    .expect_err("one target has one rule");
    assert_eq!(error.code(), "duplicate_target");
    assert_eq!(error, Error::DuplicateTarget(NEWS.to_owned()));
}

#[test]
fn an_empty_table_is_refused() {
    let error = Table::new(Vec::new(), &normalizer()).expect_err("a table with no targets");
    assert_eq!(error.code(), "empty_table");
}

#[test]
fn a_limit_of_zero_is_malformed() {
    let error = Table::new(vec![Capability::new(NEWS).limited_to(0)], &normalizer())
        .expect_err("no post can satisfy a zero limit");
    assert_eq!(error.code(), "malformed");
    let Error::Malformed { field, .. } = &error else {
        panic!("a malformed table names the field");
    };
    assert_eq!(*field, "max_body_chars");
}

#[test]
fn a_marker_that_cannot_fit_is_malformed() {
    for (limit, marker) in [(3, "..."), (1, "x")] {
        let error = Table::new(
            vec![Capability::new(NEWS).limited_to(limit).truncating(marker)],
            &normalizer(),
        )
        .expect_err("a rule that could never be satisfied");
        assert_eq!(error.code(), "malformed", "{limit} {marker:?}");
        let Error::Malformed { field, .. } = &error else {
            panic!("a malformed table names the field");
        };
        assert_eq!(*field, "overflow.marker");
    }
}

#[test]
fn a_requirement_listed_twice_is_malformed() {
    let error = Table::new(
        vec![
            Capability::new(NEWS)
                .requiring(Requirement::Title)
                .requiring(Requirement::Title),
        ],
        &normalizer(),
    )
    .expect_err("a requirement is a set");
    assert_eq!(error.code(), "malformed");
}

#[test]
fn a_destination_that_is_not_a_slug_is_malformed() {
    for destination in ["#news", "", "news room", "News"] {
        let error = Table::new(
            vec![Capability::new(NEWS).requiring_destination(destination)],
            &normalizer(),
        )
        .expect_err("a destination is a lowercase slug");
        assert_eq!(error.code(), "malformed", "{destination:?}");
    }
    let error = Table::new(
        vec![
            Capability::new(NEWS)
                .requiring_destination("news")
                .requiring_destination("news"),
        ],
        &normalizer(),
    )
    .expect_err("a destination listed twice");
    assert_eq!(error.code(), "malformed");
}

#[test]
fn a_profile_without_the_subject_role_is_refused() {
    let profile = Profile {
        roles: BTreeMap::from([(
            "participant".to_owned(),
            RoleBinding {
                prefix: "diverge:participant:".to_owned(),
                aliases: Vec::new(),
                pattern: "^diverge:participant:[a-z0-9][a-z0-9._-]*$".to_owned(),
            },
        )]),
    };
    let error = Normalizer::new(profile).expect_err("nothing can be classified as a target");
    assert_eq!(error.code(), "undeclared_role");
}

#[test]
fn an_estate_name_that_is_not_a_label_is_refused() {
    for estate in ["Example", "", "ex ample", "ex/ample"] {
        let error = Normalizer::for_estate(estate).expect_err("an estate name is a label");
        assert_eq!(error.code(), "malformed", "{estate:?}");
    }
    Normalizer::for_estate("example").expect("a label");
}

/// A source that answers with entries.
struct Fixed {
    entries: Vec<Capability>,
}

impl crosspost_normalize::CapabilitySource for Fixed {
    fn entries(&self) -> Result<Vec<Capability>, SourceError> {
        Ok(self.entries.clone())
    }
}

/// A source that cannot answer.
struct Broken;

impl crosspost_normalize::CapabilitySource for Broken {
    fn entries(&self) -> Result<Vec<Capability>, SourceError> {
        Err(SourceError::new("the table export is being rewritten"))
    }
}

#[test]
fn a_source_that_cannot_be_read_is_a_source_failure_not_a_half_table() {
    let normalizer = normalizer();
    let error = normalizer
        .table_from_source(&Broken)
        .expect_err("half a table would skip targets silently");
    assert_eq!(error.code(), "source_failure");
    let Error::Source(source) = &error else {
        panic!("the refusal keeps the source's own description");
    };
    assert!(source.message().contains("being rewritten"));
    assert!(error.to_string().contains("being rewritten"));

    let mut memory = MemoryCapabilities::new();
    memory.insert(Capability::new(NEWS));
    memory.insert(Capability::new(FEED));
    let fixed = Fixed {
        entries: vec![Capability::new(NEWS), Capability::new(FEED)],
    };
    let from_memory = normalizer.table_from_source(&memory).expect("it answers");
    let from_fixed = normalizer.table_from_source(&fixed).expect("it answers");
    assert_eq!(from_memory, from_fixed);
    assert_eq!(from_memory.len(), 2);
    assert_eq!(memory.len(), 2);
    assert!(!memory.is_empty());
}

#[test]
fn a_post_with_no_body_is_refused_before_any_target_is_planned() {
    let mut blank = post();
    blank.body = "   ".to_owned();
    let table = Table::new(vec![Capability::new(NEWS)], &normalizer()).expect("a table");
    let error = table
        .plan(&unvalidated(blank))
        .expect_err("nothing to address");
    assert_eq!(error.code(), "invalid_post");
    assert_eq!(error, Error::InvalidPost("body"));

    let mut nameless = post();
    nameless.id = " ".to_owned();
    assert_eq!(
        table
            .plan(&unvalidated(nameless))
            .expect_err("no dedupe key")
            .code(),
        "invalid_post"
    );

    let mut unsubjected = post();
    unsubjected.subject = String::new();
    assert_eq!(
        table
            .plan(&unvalidated(unsubjected))
            .expect_err("no subject")
            .code(),
        "invalid_post"
    );
}

/// The plan for one target, when the table named it.
fn plan_for<'a>(
    dispatch: &'a crosspost_normalize::Dispatch,
    target: &str,
) -> &'a crosspost_normalize::TargetPlan {
    dispatch.plan(target).expect("the table named this target")
}

#[test]
fn a_read_only_target_is_refused_outright() {
    let table = Table::new(
        vec![
            // Read-only and over its limit: read_only is reported, which is what "outright" means.
            Capability::new(MIRROR).read_only().limited_to(1),
            Capability::new(NEWS),
        ],
        &normalizer(),
    )
    .expect("a table");
    let dispatch = table.plan(&submission()).expect("a plan");
    let plan = plan_for(&dispatch, MIRROR);
    let refusal = plan.refusal().expect("a refusal");
    assert_eq!(refusal.code(), "read_only");
    assert_eq!(refusal.target(), MIRROR);
    assert!(refusal.to_string().contains("read-only"));
    assert!(plan.payload().is_none());
    assert!(plan_for(&dispatch, NEWS).is_ready());
    assert_eq!(dispatch.ready_count(), 1);
    assert_eq!(dispatch.refused_count(), 1);
}

#[test]
fn a_target_missing_a_required_part_is_refused() {
    let table = Table::new(
        vec![
            Capability::new(NEWS)
                .requiring(Requirement::Title)
                .requiring(Requirement::Author),
            Capability::new(FEED),
        ],
        &normalizer(),
    )
    .expect("a table");
    let dispatch = table.plan(&submission()).expect("a plan");
    let refusal = plan_for(&dispatch, NEWS)
        .refusal()
        .expect("a title nobody wrote");
    assert_eq!(refusal.code(), "missing_field");
    assert_eq!(
        refusal,
        &crosspost_normalize::Refusal::MissingField {
            target: NEWS.to_owned(),
            field: Requirement::Title,
        },
        "the requirements are checked in the order the capability lists them"
    );
    assert!(plan_for(&dispatch, FEED).is_ready());
}

#[test]
fn a_target_missing_a_required_destination_is_refused() {
    let mut addressed = post();
    addressed.tags.push(post_model::Tag::new("news"));
    let table = Table::new(
        vec![
            Capability::new(NEWS).requiring_destination("news"),
            Capability::new(FEED).requiring_destination("news"),
        ],
        &normalizer(),
    )
    .expect("a table");

    let dispatch = table.plan(&submission()).expect("a plan");
    assert_eq!(dispatch.refused_count(), 2, "neither target is addressed");

    let addressed_submission =
        Submission::new(&rules(), addressed, Vec::new()).expect("a submission");
    let dispatch = table.plan(&addressed_submission).expect("a plan");
    assert!(dispatch.is_complete(), "the tag addresses both targets");
}

#[test]
fn a_target_whose_body_is_too_long_is_refused() {
    let table = Table::new(
        vec![Capability::new(NEWS).limited_to(4), Capability::new(FEED)],
        &normalizer(),
    )
    .expect("a table");
    let dispatch = table.plan(&submission()).expect("a plan");
    let refusal = plan_for(&dispatch, NEWS).refusal().expect("a refusal");
    assert_eq!(refusal.code(), "body_too_long");
    let crosspost_normalize::Refusal::BodyTooLong {
        target,
        chars,
        limit,
    } = refusal
    else {
        panic!("the refusal names the lengths");
    };
    assert_eq!(target, NEWS);
    assert_eq!(*limit, 4);
    assert_eq!(
        *chars,
        "A body that fits everywhere it is offered.".chars().count()
    );
    assert!(plan_for(&dispatch, FEED).is_ready());
}

#[test]
fn a_target_that_truncates_never_reports_body_too_long() {
    let table = Table::new(
        vec![Capability::new(NEWS).limited_to(12).truncating("...")],
        &normalizer(),
    )
    .expect("a table");
    let dispatch = table.plan(&submission()).expect("a plan");
    let payload = plan_for(&dispatch, NEWS).payload().expect("a payload");
    assert!(payload.truncated);
    assert!(payload.body.chars().count() <= 12);
    assert!(payload.body.ends_with("..."));
    assert_eq!(
        payload.original_body_chars,
        "A body that fits everywhere it is offered.".chars().count()
    );
    assert!(!matches!(
        table.capability(NEWS).expect("a capability").overflow,
        Overflow::Refuse
    ));
}
