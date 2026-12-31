# post-model

A backend-neutral canonical post, and the record of where it was published. A post is one source,
one platform-local id, one canonical subject identifier, a body and the optional parts a reader sees:
title, author, tags, attachments, the post it replies to, and the instants the source reported.
Nothing here knows which platform a post came from, because the source name is classified by the
naming layer rather than listed in this crate. Two posts that share a key are one post; the merge
that puts them in order is total, so the same set of posts always comes back in the same order, and a
submission's status is derived from what each target returned rather than stored and trusted.

## Inputs and outputs

- `Rules::new(Profile, Contract) -> Result<Rules, Error>` holds the naming profile and the contract
  (two schema tags and the content-address rule for attachments). `mint_subject(source, kind, id)`
  builds `urn:<estate>:<source>:<kind>:<id>` and asks the profile whether the source is acceptable.
- `Post::new(&Rules, source, id, PostKind, body, posted_at) -> Result<Post, Error>`, or `with_id`
  when the subject already exists. Builders: `with_title`, `with_author`, `with_tag`,
  `with_attachment`, `in_reply_to`, `edited_at`. `dedupe_key()` is `<source>:<id>`, derived and
  never stored.
- `merge_posts(impl IntoIterator<Item = Post>) -> Result<Vec<Post>, Error>`: newest first by
  `posted_at`, ties broken by dedupe key, identical copies collapsed, two different posts under one
  key refused.
- `TargetResult::succeeded(target, receipt, attempted_at)`, `failed(target, detail, attempted_at)`
  and `not_attempted(target)`. `TargetState` is `NotAttempted`, `Succeeded` or `Failed`.
- `Submission::new(&Rules, Post, Vec<TargetResult>) -> Result<Submission, Error>` computes the status;
  `aggregate_status(&[TargetResult]) -> Status` is the rule on its own, and `submitted_at(at)` records
  when the submission was assembled. `Status` is `Pending`, `Partial`, `Posted` or `Failed`.
- `Contract::default()` carries this crate's own schema tags rather than a deployment's, so a caller
  that reuses the crate without renaming anything still records under a contract string it did not
  have to invent.

## Refusal codes

`Error::code()` - one code per way a record, a reference or a merge was refused.

| code | means |
|---|---|
| `missing_field` | A required field was absent, empty or whitespace. |
| `schema_violation` | The record does not conform to the contract's shape, including a subject that is not the identifier of its own `(source, id)`. |
| `invalid_timestamp` | A timestamp is not RFC 3339, or names an instant that does not exist. |
| `invalid_identifier` | A token is not an identifier of the role it was used as. |
| `invalid_content_address` | An attachment reference is not a content address under the deployment's rule. |
| `undeclared_role` | A role the record cites is not declared by the naming profile. |
| `unknown_kind` | A post kind is not in the contract's enum. |
| `unknown_state` | A target state is not in the contract's enum. |
| `unknown_status` | An aggregate status is not in the contract's enum. |
| `duplicate_target` | One target reports its outcome more than once. |
| `conflicting_post` | Two different posts carry one dedupe key. |

## Seams the caller supplies

- `naming_profile::Profile` - the source slugs, the participant role and the subject shape, as data.
  A source the profile will not classify is a refusal rather than an unchecked field.
- `Contract` - the post and submission schema tags and the attachment address rule.
- Every instant - `posted_at`, `edited_at`, `attempted_at` and `submitted_at` are strings the caller
  supplies and this crate checks for shape. There is no clock, no environment, no socket and no
  filesystem here, so the same records merge into the same order on every host.

The merge is an ordering rather than a fold, and its tie-break is the dedupe key: two instants that
are the same moment written with different offsets tie, and the key is unique within a merge, so no
pair of posts is left unordered.

## Example

```rust
use naming_profile::Profile;
use post_model::{
    Contract, Post, PostKind, Rules, Status, Submission, TargetResult, merge_posts,
};

let rules = Rules::new(Profile::default_profile(), Contract::default()).expect("rules");
let older = Post::new(
    &rules,
    "feed-a",
    "p-1",
    PostKind::Note,
    "the earlier post",
    "2026-01-02T03:04:05Z",
)
.expect("a post");
let newer = Post::new(
    &rules,
    "feed-a",
    "p-2",
    PostKind::Note,
    "the later post",
    "2026-01-02T05:00:00Z",
)
.expect("a post");

// The key is derived from the two fields, never stored.
assert_eq!(older.dedupe_key(), "feed-a:p-1");

// The merge is newest first, whatever order the posts arrive in.
let merged = merge_posts([newer.clone(), older.clone()]).expect("one order");
assert_eq!(
    merged.first().map(Post::dedupe_key),
    Some("feed-a:p-2".to_owned())
);

// A target nobody attempted keeps the submission partial rather than posted.
let submission = Submission::new(
    &rules,
    newer,
    vec![
        TargetResult::succeeded(
            "urn:diverge:relay-a:channel:c-1",
            "receipt-1",
            "2026-01-02T05:00:01Z",
        ),
        TargetResult::not_attempted("urn:diverge:relay-b:channel:c-2"),
    ],
)
.expect("a submission");
assert_eq!(submission.aggregate_status(), Status::Partial);
```
