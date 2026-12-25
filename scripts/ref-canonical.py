#!/usr/bin/env python3
"""Reference canonicalisation, extracted verbatim from loom `scripts/validate.py`.

This exists so the Rust port is checked against the *implementation* rather than against my reading
of the prose. The four functions below are copied unchanged from loom@main
(`SIGNATURE_FIELDS`, `_strip_signature`, `_canonical_value`, `canonical_bytes`); the only addition
is the CLI at the bottom.

    python3 scripts/ref-canonical.py crates/canonical-json/tests/vectors/a-as-authored.json

When loom's rule changes, this file changes with it, and the Rust golden vectors move in the same
PR. That is the whole point of a vector: it is a claim two implementations can disagree about.
"""

import argparse
import hashlib
import json

CANONICAL_RULE = "reliquary.canonical/v1"
SIGNATURE_FIELDS = (("storage", "signed_manifest"),)


def _strip_signature(value, trail=()):
    if isinstance(value, dict):
        return {
            k: _strip_signature(v, trail + (k,))
            for k, v in value.items()
            if trail + (k,) not in SIGNATURE_FIELDS
        }
    if isinstance(value, list):
        return [_strip_signature(v, trail) for v in value]
    return value


def _canonical_value(value, where="root"):
    import datetime

    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            if not isinstance(key, str):
                raise ValueError(f"{where}: object key is not a string: {key!r}")
            if not key.isascii():
                raise ValueError(f"{where}: object key is not ASCII: {key!r}")
            out[key] = _canonical_value(item, f"{where}.{key}")
        return out
    if isinstance(value, list):
        return [_canonical_value(v, f"{where}[{i}]") for i, v in enumerate(value)]
    if value is None or isinstance(value, (bool, str, int)):
        return value
    if isinstance(value, datetime.datetime):
        if value.tzinfo is not None:
            value = value.astimezone(datetime.timezone.utc).replace(tzinfo=None)
            return value.isoformat() + "Z"
        return value.isoformat()
    if isinstance(value, datetime.date):
        return value.isoformat()
    raise ValueError(f"{where}: {type(value).__name__} is not permitted in a canonical document")


def canonical_bytes(doc) -> bytes:
    return json.dumps(
        _canonical_value(_strip_signature(doc)),
        sort_keys=True,
        separators=(",", ":"),
        ensure_ascii=False,
        allow_nan=False,
    ).encode("utf-8")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("path")
    args = parser.parse_args()
    with open(args.path, encoding="utf-8") as handle:
        doc = json.load(handle)
    data = canonical_bytes(doc)
    print(json.dumps({
        "rule": CANONICAL_RULE,
        "canonical_sha256": hashlib.sha256(data).hexdigest(),
        "canonical_bytes": len(data),
        "canonical_text": data.decode("utf-8"),
    }, indent=2))


if __name__ == "__main__":
    main()
