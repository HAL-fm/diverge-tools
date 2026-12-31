# publication-sanitize

Builds a public tree from a private one, and then reads the result back with something that does not
trust the builder. Three free functions: `stage` resolves the output paths from an allow-list,
`rewrite` replaces the private tokens that are going to ship, and `verify` reads the built tree and
refuses to publish while a forbidden pattern is still in it. `Publication` wires them together.

## Inputs and outputs

- `Tree::from_files([("docs/guide.md", "text")]) -> Result<Tree, Refusal>` - a map of path to text,
  ordered by path. `TreePath::parse` refuses an absolute path, a `..` segment and a trailing `/`.
- `AllowList::new().include("docs")?.exclude("docs/internal.md")?.replace(target, source)?`.
- `RuleSet::new(vec![Rule::new("host", "word:private-token", "text:public-token")?], vec![Forbidden::new("host", "word:private-token", "why")?])`.
  A `Pattern` is `word:`, `prefixed:`, `address:` or `subdomain:`; a `StandIn` is `text:<literal>`
  or `template:<literal with \1..\9>`.
- `stage(&Tree, &AllowList) -> Result<Staged, Refusal>`; `Staged::tree()`, `withheld()`,
  `into_tree()`, `summary()`.
- `rewrite(&Tree, &RuleSet) -> Result<(Tree, RewriteSummary), Refusal>`.
- `verify(&Tree, &RuleSet) -> Result<Vec<Finding>, Refusal>`, where an empty vector is a clean tree.
- `Publication::new(allow, rules)?.run(&Tree) -> Result<Published, Refusal>`. `Published` is
  `Clean { tree, report }` or `Withheld { tree, report, findings }`; `is_clean()`, `tree()`,
  `findings()`, `exit_code()` and `render()`.

A `StandIn` counts nothing and remembers nothing, so the same private token becomes the same public
token in every file and on every run, and a public tree diffs cleanly against the last one.

## Refusal codes

| code | what it means |
|---|---|
| `bad_path` | a path is empty, absolute, carries `..` or a control byte, or contains a backslash |
| `unsupported_version` | a rule set or allow-list declares a version this crate does not implement |
| `unknown_pattern` | a pattern spec names a kind this crate does not match |
| `bad_pattern` | a pattern body does not parse for its kind |
| `bad_stand_in` | a stand-in is empty (a deletion) or malformed |
| `unbound_group` | a stand-in refers to a capture group the pattern does not have |
| `bad_kind` | a rule or forbidden kind is not a usable label |
| `forbidden_without_stand_in` | a forbidden pattern no rewrite rule covers |
| `no_forbidden_patterns` | a rule set with nothing to hunt, so the verifier cannot fail |
| `empty_allow_list` | an allow-list that names nothing |
| `empty_publication` | the allow-list was honoured and produced nothing |
| `missing_input` | an allow-list entry names a path the private tree does not have |
| `duplicate_target` | two producers claim one output path |
| `excluded_target` | a replacement writes to an excluded path |
| `empty_tree` | `stage` or `verify` was given a tree with no files |

A rule set that cannot apply is refused rather than ignored, because a forbidden pattern nothing
rewrites can never be made unreachable, and a verifier that cannot fail is not a verifier.

## Seams the caller supplies

- `TreeSource` - where a private tree comes from, for a caller reading one off a disk or a store.
  The crate ships the in-memory implementation, and no decision needs the trait.
- The allow-list and the rule set - the two declarations that decide what ships and what a token
  becomes.
- Nothing else. No filesystem, no clock, no process, and no regular expressions.

## Example

```rust
use publication_sanitize::{
    AllowList, Forbidden, Publication, Rule, RuleSet, Tree, TreePath,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The private tree, as data. One file is listed, one is excluded, one is never mentioned.
    let private = Tree::from_files([
        ("docs/guide.md", "Run this on node-7 at 198.51.100.7.\n"),
        ("docs/internal.md", "Notes about node-7.\n"),
        ("build.key", "not for publication\n"),
    ])?;

    // The list decides what is read: `docs/internal.md` is excluded and `build.key` is unlisted.
    let allow = AllowList::new()
        .include("docs")?
        .exclude("docs/internal.md")?;

    // Every forbidden pattern is covered by a rewrite rule, or the set is refused.
    let rules = RuleSet::new(
        vec![
            Rule::new("host", "word:node-7", "text:primary-node")?,
            Rule::new("address", "address:198.51.100", "template:192.0.2.\\1")?,
        ],
        vec![
            Forbidden::new("host", "word:node-7", "a private host name")?,
            Forbidden::new("address", "address:198.51.100", "a private address")?,
        ],
    )?;

    let published = Publication::new(allow, rules)?.run(&private)?;
    assert!(published.is_clean());
    assert_eq!(published.exit_code(), 0);

    // The stand-in is stable: the host octet survives, the network does not.
    let guide = TreePath::parse("docs/guide.md")?;
    assert_eq!(
        published.tree().get(&guide),
        Some("Run this on primary-node at 192.0.2.7.\n")
    );

    // Nothing the list did not name reached the public tree.
    assert_eq!(published.tree().len(), 1);
    assert!(published.render().contains("verified clean"));
    Ok(())
}
```
