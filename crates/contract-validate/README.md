# contract-validate

Validates a declared artifact against rules the caller supplies: structure, cross-field consistency,
retention vocabulary and pinned digests, in one report. Nothing is read from a path, a clock, an
environment variable or a socket, so the same inputs give the same report.

## Inputs and outputs

`Validator::new(spec: Spec, relations: Vec<Relation>, retention: Option<Retention>) -> Result<Self, Refusal>`,
then `validate(&Document) -> Report`.

- `Spec::new(vec![Field::required("release", FieldType::Text)?])?` declares the structure;
  `Field::optional` and `FieldType::parse` cover the rest of the small type language.
- `Relation::at_most("revision", "revision_max")` is one of five cross-field statements: equality,
  ordering, membership, exactly-one-of and implication.
- `Document::new("release.json", Value::object([("release", Value::text("chart"))]))?` is the
  artifact. `Value` is text, integer, boolean, null, array or object.
- `Retention` plus a `Vocabulary` are the retention layer, all caller data.

`Report` answers `codes() -> Vec<&'static str>`, `findings() -> &[Finding]`,
`refusal() -> Option<&Finding>` (the one finding to report when there are several), `is_clean()`,
`unjudged() -> &[String]` for relations that never ran, and `unclassed() -> &[String]`.
`backward_compatibility(&Spec, &Spec) -> Vec<Break>` compares an old contract with a new one.

## Refusal codes

Finding codes, the codes a report carries:

| code | layer | what it says |
|---|---|---|
| `missing_field` | schema | a required field is absent |
| `unknown_field` | schema | a field the spec does not declare, under the `refuse` policy |
| `wrong_type` | schema | a value is not the declared type; a present-but-empty text is one |
| `not_in_set` | schema | a value is not one of a declared closed set |
| `equal_mismatch` | consistency | two fields a relation equates disagree |
| `ordering_violated` | consistency | a field is greater than the one it must be at most |
| `ordering_not_comparable` | consistency | an ordering operand is not an integer |
| `membership_violated` | consistency | a value is not in the list another field declares |
| `membership_not_comparable` | consistency | a membership operand is not text or a list of text |
| `one_of_conflict` | consistency | more than one field of an exactly-one-of relation is declared |
| `one_of_absent` | consistency | no field of an exactly-one-of relation is declared |
| `implication_violated` | consistency | a premise holds and its conclusion does not |
| `implication_not_comparable` | consistency | a premise is a value that is not text |
| `retention_absent` | retention | the document declares no retention value |
| `retention_unregistered` | retention | the class is not in the vocabulary, or none was supplied |
| `retention_window_absent` | retention | a classed document records no window |
| `retention_kind_absent` | retention | a restricted class on a document with no declared kind |
| `retention_not_permitted` | retention | the class is not permitted on this artifact kind |
| `retention_marker_not_permitted` | retention | the unclassed marker where a class is required |
| `pin_absent` | integrity | an active pin names an artifact that was not supplied |
| `digest_drift` | integrity | the bytes do not have the pinned digest |
| `field_removed` | compatibility | a field the old contract declared is gone |
| `type_retyped` | compatibility | a field's type changed |
| `newly_required` | compatibility | a field that was optional, or absent, is now required |
| `set_narrowed` | compatibility | a closed set lost members |
| `unknown_policy_tightened` | compatibility | unknown fields were ignored and are now refused |

Refusal codes mean no rule judged anything, so a refusal carries no finding:

| code | what happened |
|---|---|
| `malformed_document` | a document identifier that is empty, not printable ASCII or padded, or a body that is not an object |
| `malformed_field` | a field name that is not an identifier, or a closed-set member that is empty or not printable ASCII |
| `duplicate_field` | one spec declares a field twice |
| `empty_spec` | a spec declares no field, so it would pass every document |
| `empty_set` | a closed set declares no member, so it would refuse every document |
| `unknown_field_type` | a type word this crate does not implement |
| `field_type_needs_operand` | a structural type word given without its members or nested spec |
| `malformed_rule` | a relation whose operands are not a relation |
| `unknown_rule_kind` | a relation kind this crate does not implement |
| `malformed_pin` | a pin name that is not an identifier |
| `duplicate_pin` | one pin set names an artifact twice |
| `duplicate_active_pin` | one pin set carries two active pins for one artifact |
| `malformed_digest` | a pinned digest that is not 64 lowercase hex digits |
| `malformed_class` | a class name that is not an identifier |
| `duplicate_class` | one vocabulary declares a class twice |
| `marker_declared_as_class` | a vocabulary declares its own marker as a class |
| `malformed_vocabulary` | an unusable marker, or a field mapping naming one field twice |

## Seams the caller supplies

Everything: the spec, the relations, the retention vocabulary, the pinned digests and the vendored
bytes. There is no loader and no default vocabulary, and the digest is computed here rather than
passed in, because a digest seam lets a caller make `digest_drift` unreachable.

## Example

```rust
use contract_validate::{
    Code, Document, Field, FieldType, Relation, Spec, Validator, Value,
};

fn main() -> Result<(), contract_validate::Refusal> {
let spec = Spec::new(vec![
    Field::required("release", FieldType::Text)?,
    Field::required("revision", FieldType::Integer)?,
    Field::required("revision_max", FieldType::Integer)?,
])?;

let validator = Validator::new(
    spec,
    vec![Relation::at_most("revision", "revision_max")],
    None,
)?;

let document = Document::new(
    "release.json",
    Value::object([
        ("release", Value::text("chart")),
        ("revision", Value::integer(9)),
        ("revision_max", Value::integer(7)),
    ]),
)?;

let report = validator.validate(&document);
assert_eq!(report.codes(), ["ordering_violated"]);
assert_eq!(report.refusal().map(|finding| finding.code()), Some(Code::OrderingViolated));
Ok(())
}
```
