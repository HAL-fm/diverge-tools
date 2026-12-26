#!/usr/bin/env python3
"""The reference oracle for `crates/attestation`.

`reference/attestation.py` is the reference module, copied with the deployment's vocabulary neutralised
(named in that file's header), plus the contract schema it validates against and a ten-line loader for it
(`reference/loom.py` says why the loader is reimplemented).

Two kinds of case, as in the other harnesses: **behaviour** (what the reference accepts, refuses or
reports) and **serialisation** (the exact canonical bytes a signature covers, over an activity written in
the port's vocabulary — `canonical_activity` does not care what the fields are called, so the bytes are
gradeable even though three names differ).

    python3 scripts/ref-attestation/main.py > crates/attestation/tests/vectors/reference.json
"""

from __future__ import annotations

import hashlib
import hmac
import json
import sys
import types
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from reference import attestation as at  # noqa: E402

ARTIFACT = "artifact://sha256/" + "a" * 64
ACTOR = "example:agent:tars"
PUBLISHED = "2026-11-17T00:00:00Z"
ACTIVITY_ID = "urn:example:activity:00000000-0000-4000-8000-000000000000"
TARGET = "urn:example:collection:audit"
KEY = b"k" * 32
KEY_ID = "agent-gateway"


class HmacSigner:
    """The verifier interface the reference calls: `verify(key_id=, data=, signature=)`."""

    def sign(self, key_id: str, data: bytes) -> types.SimpleNamespace:
        tag = hmac.new(KEY, data, hashlib.sha256).hexdigest()
        return types.SimpleNamespace(key_id=key_id, signature=tag)

    def verify(self, key_id: str, data: bytes, signature: str) -> bool:  # noqa: ARG002
        return hmac.compare_digest(self.sign(key_id, data).signature, signature)


SIGNER = HmacSigner()


def activity(**overrides) -> dict:
    base = at.build_activity(
        actor=ACTOR, artifact=ARTIFACT, published=PUBLISHED, activity_id=ACTIVITY_ID
    )
    base.update(overrides)
    return base


def refusal(fn, *args, **kwargs) -> dict:
    try:
        fn(*args, **kwargs)
    except ValueError as error:
        return {"outcome": "refused", "message": str(error).splitlines()[0][:160]}
    return {"outcome": "accepted"}


def main() -> int:
    cases: list[dict] = []

    def add(name: str, **fields) -> None:
        cases.append({"case": name, **fields})

    # --- build ------------------------------------------------------------
    built = activity()
    add(
        "a_conforming_activity_is_built",
        outcome="built",
        conforms=at.validate_against_loom_contract("activity", built) == [],
        type=built["type"],
        object=built["object"],
        id_prefix=built["id"].rsplit(":", 1)[0] + ":",
        published=built["published"],
        keys=sorted(built),
    )

    for bad in (
        "https://example.test/receipt.json",
        "urn:example:forge:repo:x",
        "artifact://sha256/notahash",
        "artifact://sha256/" + "a" * 63,
        "",
    ):
        add(
            f"object_refused:{bad[:28]}",
            **refusal(at.build_activity, actor=ACTOR, artifact=bad, published=PUBLISHED),
        )

    for bad in ("@tars:example.test", "https://example.test/tars", "tars", ""):
        add(
            f"actor_refused:{bad[:28]}",
            **refusal(at.build_activity, actor=bad, artifact=ARTIFACT, published=PUBLISHED),
        )

    add(
        "an_unknown_type_is_refused",
        **refusal(
            at.build_activity,
            actor=ACTOR,
            artifact=ARTIFACT,
            activity_type="Publish",
            published=PUBLISHED,
        ),
    )
    add(
        "every_contract_type_is_accepted",
        outcome="built",
        types=sorted(
            t
            for t in at.ACTIVITY_TYPES
            if at.validate_against_loom_contract(
                "activity",
                at.build_activity(
                    actor=ACTOR, artifact=ARTIFACT, activity_type=t, published=PUBLISHED
                ),
            )
            == []
        ),
    )
    add(
        "a_flag_carries_a_target",
        outcome="built",
        target=at.build_activity(
            actor=ACTOR,
            artifact=ARTIFACT,
            activity_type="Flag",
            target=TARGET,
            published=PUBLISHED,
        )["target"],
    )
    bad_digest = refusal(at.artifact_digest, "https://example.test/thing")
    add(
        "the_digest_is_extractable",
        outcome="digest",
        digest=at.artifact_digest(ARTIFACT),
        refuses_a_non_artifact=bad_digest["outcome"],
    )

    # --- schema -----------------------------------------------------------
    add(
        "a_missing_field_is_a_contract_error",
        outcome="schema",
        errors=at.validate_against_loom_contract("activity", {"type": "Create"}),
    )
    add(
        "an_unknown_type_is_a_contract_error",
        outcome="schema",
        errors=at.validate_against_loom_contract("activity", {**activity(), "type": "Publish"}),
    )
    add(
        "a_context_that_is_not_the_contract_is_a_contract_error",
        outcome="schema",
        errors=at.validate_against_loom_contract(
            "activity", {**activity(), "@context": ["https://www.w3.org/ns/activitystreams"]}
        ),
    )
    add(
        "a_published_that_is_not_a_date_time_is_a_contract_error",
        outcome="schema",
        errors=at.validate_against_loom_contract(
            "activity", {**activity(), "published": "yesterday"}
        ),
    )
    # The reference's validator ignores every `format` assertion, so a schema that says `uri` and
    # `date-time` enforces neither. These three record that gap.
    add(
        "a_non_uri_id_is_not_a_contract_error",
        outcome="schema",
        errors=at.validate_against_loom_contract("activity", {**activity(), "id": "not a uri"}),
    )
    add(
        "a_non_uri_target_is_not_a_contract_error",
        outcome="schema",
        errors=at.validate_against_loom_contract(
            "activity", {**activity(), "target": "not a uri"}
        ),
    )
    add(
        "a_non_uri_recipient_is_not_a_contract_error",
        outcome="schema",
        errors=at.validate_against_loom_contract(
            "activity", {**activity(), "to": ["not a uri"]}
        ),
    )

    non_artifact = {
        "@context": ["https://www.w3.org/ns/activitystreams", {"ext": "urn:example:ext:"}],
        "id": ACTIVITY_ID,
        "type": "Create",
        "actor": ACTOR,
        "object": "https://example.test/receipt.json",
        "published": PUBLISHED,
    }
    attestation_verdict = refusal(at.assert_is_attestation, non_artifact)
    add(
        "a_schema_valid_activity_that_is_not_an_attestation",
        outcome=attestation_verdict["outcome"],
        conforms=at.validate_against_loom_contract("activity", non_artifact) == [],
        message=attestation_verdict.get("message", ""),
    )

    # --- serialisation and signing ---------------------------------------
    fixed = activity(**{"type": "Flag", "target": TARGET})
    canonical = at.canonical_activity(fixed)
    add(
        "the_canonical_bytes",
        outcome="serialised",
        canonical=canonical.decode("utf-8"),
        sha256=hashlib.sha256(canonical).hexdigest(),
    )
    reordered = {key: fixed[key] for key in reversed(list(fixed))}
    add(
        "the_canonical_bytes_ignore_key_order",
        outcome="serialised",
        equal=at.canonical_activity(fixed) == at.canonical_activity(reordered),
    )

    signature = SIGNER.sign(KEY_ID, canonical)
    block = at.signature_block(signature.key_id, signature.signature, 1)
    add(
        "the_signature_block_declares_its_scope",
        outcome="block",
        signed_what=block["signed_what"],
        key_version=block["key_version"],
        keys=sorted(block),
    )
    add(
        "a_signed_activity_verifies",
        outcome="verified",
        verified=at.verify_attestation(fixed, block, SIGNER),
    )
    tampered = {**fixed, "type": "Delete"}
    add(
        "a_tampered_activity_does_not_verify",
        outcome="verified",
        verified=at.verify_attestation(tampered, block, SIGNER),
    )
    add(
        "an_unknown_scope_is_refused",
        **refusal(
            at.verify_attestation,
            fixed,
            {"key_id": KEY_ID, "value": signature.signature, "signed_what": "other/v1"},
            SIGNER,
        ),
    )
    add(
        "a_signature_from_another_key_does_not_verify",
        outcome="verified",
        verified=at.verify_attestation(
            fixed,
            at.signature_block(KEY_ID, "0" * 64, 1),
            SIGNER,
        ),
    )

    json.dump({"case_count": len(cases), "cases": cases}, sys.stdout, indent=2, sort_keys=True)
    sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
