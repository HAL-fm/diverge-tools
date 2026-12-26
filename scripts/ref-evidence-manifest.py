#!/usr/bin/env python3
"""The reference oracle for `crates/evidence-manifest`.

The crate produces bytes a signature covers, so per the track contract it ships the vectors it was built
against, and those vectors come from an implementation other than the port. Three exist here, and all three
are used:

* **the canonical form** - `scripts/ref-canonical.py`, which is `canonical_bytes` copied verbatim out of the
  reference validator. This is the implementation the whole workspace signs through, so the manifest's bytes
  are checked against it rather than against the Rust port's own idea of sorted keys.

* **the digest** - `hashlib.sha256`, which is what `sha256sum <payload>` runs. A content address is that hex
  string and nothing else.

* **the tag** - `hmac.new(key, data, hashlib.sha256)`, the primitive both the port and the reference's transit
  backend compute. The key is zero entropy on purpose: the leak scan then has nothing to find and the tag is
  still a real HMAC over the real bytes.

Two of the recorded cases are claims the port could get wrong on its own and never notice: that a string
timestamp keeps the spelling the producer wrote (the rule normalises only values a loader *typed* as
timestamps), and that the signature field is excluded from the bytes it covers.

    python3 scripts/ref-evidence-manifest.py > crates/evidence-manifest/tests/vectors/reference.json
"""

from __future__ import annotations

import hashlib
import hmac
import importlib.util
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VECTORS = ROOT / "crates" / "evidence-manifest" / "tests" / "vectors"

# The canonical form, loaded from the file that is the workspace's reference implementation of it.
_spec = importlib.util.spec_from_file_location("ref_canonical", ROOT / "scripts" / "ref-canonical.py")
ref_canonical = importlib.util.module_from_spec(_spec)
assert _spec.loader is not None
_spec.loader.exec_module(ref_canonical)

KEY = b"k" * 32
KEY_ID = "evidence-gateway"
SIGNED_WHAT = "canonical/v1"
PAYLOAD = b'{"case":"0001","note":"one decision, one artifact"}\n'
UNREGISTERED = "kept-forever"


def load(name: str) -> dict:
    with (VECTORS / name).open(encoding="utf-8") as handle:
        return json.load(handle)


def canonical_text(doc: dict) -> str:
    return ref_canonical.canonical_bytes(doc).decode("utf-8")


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def tag(data: bytes) -> str:
    return hmac.new(KEY, data, hashlib.sha256).hexdigest()


def membership(table: dict, name: str) -> str:
    """What the table says a name is. The same question `RetentionTable::resolve` answers."""
    if any(entry.get("class") == name for entry in table.get("classes", [])):
        return "class"
    if table.get("marker", {}).get("name") == name:
        return "marker"
    return "unregistered"


def main() -> None:
    manifest = load("manifest.json")
    table = load("retention-table.json")

    bytes_ = ref_canonical.canonical_bytes(manifest)
    canonical = bytes_.decode("utf-8")

    # A loader that typed an unquoted scalar as a timestamp is normalised by the rule; a string is not. The
    # oracle records the rule's own answer for both spellings of one instant, so the port can be held to it.
    offset = {"created_at": manifest["created_at"]}
    utc = {"created_at": "2026-09-22T10:00:00Z"}

    # The signature field is excluded from what the signature covers, which is what lets a document carry its
    # own tag. Only the tag is excluded, though - the scope it declares is inside the bytes, which is why the
    # order of operations is: declare the scope, canonicalise, sign. Recorded as a claim rather than assumed:
    # the oracle canonicalises the scoped document, inserts the tag over those bytes, and compares.
    scoped = json.loads(json.dumps(manifest))
    scoped["storage"]["signed_what"] = SIGNED_WHAT
    scoped_bytes = ref_canonical.canonical_bytes(scoped)
    signed = json.loads(json.dumps(scoped))
    signed["storage"]["signed_manifest"] = tag(scoped_bytes)

    names = [*table["vocabulary"], table["marker"]["name"], UNREGISTERED]
    windows = {entry["class"]: entry["default_window"] for entry in table["classes"]}

    cases = [
        {
            "case": "the_canonical_bytes",
            "canonical": canonical,
            "canonical_sha256": sha256(bytes_),
            "canonical_bytes": len(bytes_),
            "rule": ref_canonical.CANONICAL_RULE,
        },
        {
            "case": "the_signature_tag",
            "key_id": KEY_ID,
            "signed_what": SIGNED_WHAT,
            "tag": tag(bytes_),
            "covers": "the canonical bytes of the manifest, with the signature field excluded",
        },
        {
            "case": "the_payload_digest",
            "payload": PAYLOAD.decode("utf-8"),
            "size_bytes": len(PAYLOAD),
            "digest": sha256(PAYLOAD),
        },
        {
            "case": "a_string_timestamp_keeps_its_spelling",
            "authored": canonical_text(offset),
            "utc": canonical_text(utc),
            "equal": canonical_text(offset) == canonical_text(utc),
            "means": "the rule normalises a value a loader typed as a timestamp; a string is never touched, so "
            "a port that rewrote the offset to Z would produce bytes no reference verifier reproduces",
        },
        {
            "case": "the_signature_field_is_excluded",
            "scoped_canonical": scoped_bytes.decode("utf-8"),
            "canonical": canonical_text(signed),
            "equal": canonical_text(signed) == scoped_bytes.decode("utf-8"),
            "means": "storage.signed_manifest is excluded from the bytes; storage.signed_what is inside them",
        },
        {
            "case": "the_retention_table",
            "registry": table["registry"],
            "version": table["version"],
            "marker": table["marker"]["name"],
            "classes": sorted(windows),
            "windows": windows,
            "names": {name: membership(table, name) for name in names},
        },
    ]

    print(
        json.dumps(
            {"case_count": len(cases), "generator": "scripts/ref-evidence-manifest.py", "cases": cases},
            indent=2,
            sort_keys=True,
        )
    )


if __name__ == "__main__":
    main()
