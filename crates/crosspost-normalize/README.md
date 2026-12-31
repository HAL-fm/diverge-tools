# crosspost-normalize

One submission in, one payload per target out, and refusals that stay where they happened. A
post is written once and published in several places, and no two places accept the same
thing: one has a character limit, one insists on a title, one is a read-only mirror that must
never be written to. This crate turns one submission into a payload per target, driven by a
capability table an operator supplies as data. It delivers nothing - a payload is what a
target is asked to accept, not a receipt.

## Inputs and outputs

`Table::plan(&Submission) -> Result<Dispatch, Error>`:

- The submission is a post with an identifier, a subject, a body and whatever optional parts
  it carries: title, author, tags, attachments, the post it replies to.
- A `Capability::new(target)` declares what one target accepts, narrowed with
  `.limited_to(chars)`, `.requiring(Requirement)`, `.requiring_destination(tag)`,
  `.truncating(marker)` and `.read_only()`. With no declared rule, a body that does not fit is
  refused, and a required destination is satisfied by a tag of that name and nothing else.
- `Dispatch` has one `TargetPlan` per table entry, in target order: `target()`, `outcome()`,
  `payload()`, `refusal()`, `is_ready()`. A `Payload` carries the addressed target, the subject
  and dedupe key, the post's kind and instants, title, author, tags and attachments, and the
  body it is asked to accept with `body_chars`, `original_body_chars` and `truncated`.
  `Dispatch::payloads()`, `refusals()`, `ready_count()` and `refused_count()` fold the set.

A target that cannot be made valid fails alone, as a refusal carrying its own target, while
every other target still receives a payload. Two entries for one target are a routing
conflict, and the table is refused as a whole.

## Refusal codes

A refused target is data, not an error, and each one has a stable code:

| code | means |
|---|---|
| `read_only` | the table marks this target as one that must not be written to |
| `missing_field` | a part of the post this target requires is absent or blank |
| `missing_destination` | the post does not carry a tag naming a required destination |
| `body_too_long` | the body is over the limit and the target refuses over-long bodies |

The checks run in one fixed order and the first failure is reported: `read_only` first,
because its body is not examined at all, then the required parts, then the required
destinations, then the body limit. A table that cannot be used at all is refused with an
`Error` before any target is planned:

| code | means |
|---|---|
| `missing_field` | a required field was absent, empty or whitespace |
| `malformed` | a field is shaped in a way the contract does not allow |
| `duplicate_target` | two entries in the table name one target |
| `empty_table` | the table names no targets, so a dispatch would reach nobody while reading as a plan that covered everybody |
| `invalid_identifier` | a token is not an identifier of the role it was used as |
| `undeclared_role` | the naming profile does not declare the role a target or the subject carries |
| `invalid_post` | the post has no identifier, subject or body, so it cannot be addressed |
| `source_failure` | a capability source could not be read |

## Seams the caller supplies

- `CapabilitySource`: `entries() -> Result<Vec<Capability>, SourceError>`. `MemoryCapabilities`
  is the in-crate implementation, and an operator implements the trait over its own
  configuration.
- The target vocabulary: a `Normalizer` holds a naming `Profile` and the `Registry` derived
  from it. `Normalizer::for_estate(root)` names a root, `Normalizer::default_profile()` keeps
  the default shape, and a deployment with its own identifiers supplies its own profile.
  Nothing in this crate spells a platform, a vendor or a product name.
- The attempt instant: nothing here mints a timestamp, so a caller that records when it
  attempted delivery supplies that itself.

## Example

This is the crate's doctest, so it runs under `cargo test -p crosspost-normalize --doc`.

```rust
use crosspost_normalize::{Capability, Normalizer, Requirement};
use naming_profile::Profile;
use post_model::{Contract, Post, PostKind, Rules, Submission, Tag};

let rules = Rules::new(
    Profile::default_profile_for_estate("example").expect("an estate name"),
    Contract::default(),
)
.expect("the default profile declares subject");
let post = Post::new(
    &rules,
    "forum.example",
    "abc123",
    PostKind::Announcement,
    "A body that fits everywhere it is offered.",
    "2026-12-30T10:00:00Z",
)
.expect("a well-formed post")
.with_title("A title")
.with_tag(Tag::new("news").in_vocabulary("topic"));
let submission =
    Submission::new(&rules, post, Vec::new()).expect("a submission with no outcomes yet");

let normalizer = Normalizer::for_estate("example").expect("the default profile declares subject");
let table = normalizer
    .table(vec![
        Capability::new("urn:example:chat.example:channel:news")
            .limited_to(200)
            .requiring(Requirement::Title),
        Capability::new("urn:example:mirror.example:channel:archive").read_only(),
    ])
    .expect("a table with one rule per target");

let dispatch = table.plan(&submission).expect("a plan for every target");
assert_eq!(dispatch.len(), 2);
assert_eq!(dispatch.ready_count(), 1);
assert_eq!(dispatch.refused_count(), 1);

// One target failing is that target's row, and no other target's.
let mirror = dispatch
    .plan("urn:example:mirror.example:channel:archive")
    .expect("the table named this target");
assert_eq!(mirror.refusal().expect("a refusal").code(), "read_only");
assert!(dispatch
    .plan("urn:example:chat.example:channel:news")
    .expect("the table named this target")
    .is_ready());
```
