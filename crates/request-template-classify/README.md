# request-template-classify

An offline classifier for requests seen at a web edge. `normalise` turns a raw request path into a
template - the query dropped, the path decoded once, long hex runs, long tokens and digit runs
replaced with placeholders, repeated slashes collapsed - and `classify` assigns that template a class
from a fixed vocabulary with a reason and a confidence. Reading the corpus and writing the table stay
with the caller.

## Inputs and outputs

`normalise(&str)` returns a `String` and cannot fail. `classify(&template, &Statuses, &UserAgents,
&Rules)` returns a `Verdict { class, reason, confidence }`, where `Class` is one of `access`, `error`,
`recon`, `injection`, `auth_probe`, `tooling`, `noise` or `unknown`. `Statuses::insert` and
`Statuses::insert_parsed` accumulate counts per status key; `UserAgents::of` takes every agent
observed for a record group, so a scanner wins if any of them is one.

## Refusal codes

| code | meaning |
|---|---|
| `negative_count` | a status count is negative, which would cancel a real one out |
| `count_not_an_integer` | a count arrived as text that is not an integer |
| `total_overflow` | summing the counts for one template no longer fits in a `u64` |

Four malformed shapes the reference raised on cannot be spelled here at all, because the path is a
`&str`, a count is an `i64`, a status key is a `&str` and an absent set is an empty `Statuses`.
`unknown` is an answer rather than a refusal: it is the last step of `classify` and carries
confidence `0.0`.

## Seams the caller supplies

`Rules` carries the deployment's own automation path, the scanner user agents it watches and the path
prefixes and file suffixes it considers worth probing, with a neutral default that names no product
and empty scanner and own-automation lists. `UserAgents` and `Statuses` are what the caller observed.
The structural patterns - hex runs, tokens, digits, slashes, traversal and injection markers - are
compiled in, because they are what a URL is rather than facts about a deployment. Nothing here opens
a socket, reads a file, consults a clock or reads an environment variable.

## Example

```rust
use request_template_classify::{
    classify, normalise, Class, Reason, Rules, Statuses, UserAgents,
};

fn main() -> Result<(), request_template_classify::ClassifyError> {
    // The query is dropped and digit runs become `{n}`.
    let template = normalise("/reports/2026/42?sort=asc");
    assert_eq!(template, "/reports/{n}/{n}");

    let mut statuses = Statuses::new();
    statuses.insert("2", 40)?;
    let agents = UserAgents::of(["a-real-browser/1.0"]);
    let rules = Rules::neutral();

    let verdict = classify(&template, &statuses, &agents, &rules)?;
    assert_eq!(verdict.class, Class::Unknown);

    // The default auth vocabulary classifies a login surface without any deployment data.
    let login = normalise("/login?next=/settings");
    assert_eq!(login, "/login");
    let verdict = classify(&login, &statuses, &agents, &rules)?;
    assert_eq!(verdict.class, Class::AuthProbe);
    assert_eq!(verdict.reason, Reason::AuthEndpoint);
    Ok(())
}
```
