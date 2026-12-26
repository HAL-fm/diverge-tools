#!/usr/bin/env python3
"""The reference oracle for `crates/auth-context`.

`reference/auth_context.py` is the reference module, copied with the deployment's constants neutralised
(named in that file's header). This script runs a fixed table of cases through it and prints the outcome of
each as JSON, so the port is graded against the code it was ported from rather than against expectations
typed by hand.

Two kinds of case:

- **behaviour** — through the reference's `verify()`/`capabilities_for()`, recording the refusal reason and
  the capabilities. The port's field names differ in three places (`discord_user_id` → `subject`,
  `discord_username` → `subject_display`, `room_id` → `audience`), so these are graded on outcomes, not bytes.
- **serialisation** — the reference's `canonical()` and an HMAC over it, over a claims dict written in the
  port's vocabulary. `canonical()` does not care what the fields are called, so these grade the exact bytes
  and the exact signature the port must produce.

The clock is pinned everywhere; nothing here reads the wall clock except `build()`, which is given `now`.

    python3 scripts/ref-auth-context/main.py > crates/auth-context/tests/vectors/reference.json
"""

from __future__ import annotations

import hashlib
import hmac
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from reference import auth_context as ac  # noqa: E402

ISSUER = "@gateway:example.test"
AUDIENCE = "!room:example.test"
NOW = 1_763_500_000
KEY = b"k" * 32


class HmacSigner:
    """The reference's Signer/Verifier protocol, over HMAC-SHA256 with a zero-entropy key."""

    def sign(self, key_id: str, data: bytes) -> dict:  # noqa: ARG002 - the protocol's shape
        return {"signature": hmac.new(KEY, data, hashlib.sha256).hexdigest()}

    def verify(self, key_id: str, data: bytes, signature: str) -> bool:  # noqa: ARG002
        return hmac.compare_digest(self.sign(key_id, data)["signature"], signature)


SIGNER = HmacSigner()


def claims(**overrides) -> dict:
    base = ac.build(
        issuer=ISSUER,
        key_id="agent-gateway",
        discord_user_id="user-1",
        discord_username="tester",
        roles=["tester"],
        command="/search find",
        parameters={"query": "who is first"},
        room_id=AUDIENCE,
        now=NOW,
    )
    # `build` mints a random txn id and nonce; pin both so a vector is reproducible.
    base["txn_id"] = "txn-0001"
    base["nonce"] = "nonce-0000000000000001"
    base.update(overrides)
    return base


def content(**overrides) -> dict:
    return {ac.AUTH_CONTEXT_KEY: ac.sign(claims(**overrides), SIGNER)}


def outcome(payload: dict, *, now: int = NOW + 10, audience: str = AUDIENCE,
            seen: set | None = None) -> dict:
    try:
        result = ac.verify(payload, SIGNER, room_id=audience, now=now, seen_nonces=seen)
    except ac.AuthError as error:
        return {"outcome": "refused", "reason": error.reason}
    return {
        "outcome": "verified",
        "command": result.command,
        "principal": result.principal,
        "capabilities": result.capabilities,
    }


def case(name: str, payload: dict, **kwargs) -> dict:
    result = outcome(payload, **kwargs)
    if kwargs.get("seen") is not None:
        result["seen_nonces"] = sorted(kwargs["seen"])
    return {"case": name, **result}


def main() -> int:
    cases: list[dict] = []

    # --- the reference's own tests ---------------------------------------
    cases.append(case("a_signed_command_verifies_and_names_the_human", content(),
                      now=NOW + 10))
    cases.append(case("capabilities_come_from_the_roles_table", content(),
                      now=NOW + 10))
    # Tampering means editing what was signed, not signing something else and calling it tampered.
    tampered_command = content()
    tampered_command[ac.AUTH_CONTEXT_KEY]["command"] = "/search find --all"
    cases.append(case("changing_the_command_breaks_the_signature", tampered_command,
                      now=NOW + 10))
    tampered_roles = content()
    tampered_roles[ac.AUTH_CONTEXT_KEY]["roles"] = ["tester", "lead"]
    cases.append(case("adding_a_role_breaks_the_signature", tampered_roles, now=NOW + 10))
    cases.append(case("another_audience_is_refused", content(),
                      now=NOW + 10, audience="!other:example.test"))
    cases.append(case("an_expired_command_is_refused", content(), now=NOW + 200))
    cases.append(case("a_future_command_is_refused", content(), now=NOW - 60))
    cases.append(case("an_issuer_outside_the_realm_is_refused",
                      content(issuer="@gateway:elsewhere.test"), now=NOW + 10))
    cases.append(case("an_unsupported_version_is_refused",
                      content(v=2), now=NOW + 10))
    # `sign()` refuses to sign another scope, so the differently-scoped payload is signed by hand: the
    # point of the case is that a *valid* signature over the wrong scope is still refused.
    altered = {**claims(), "signed_what": "another/v1"}
    altered["signature"] = SIGNER.sign("k", ac.canonical(altered))["signature"]
    cases.append(case("a_different_scope_is_refused", {ac.AUTH_CONTEXT_KEY: altered}, now=NOW + 10))
    cases.append(case("content_without_the_key_is_refused", {}, now=NOW + 10))
    cases.append(case("a_public_caller_may_not_plan_a_story",
                      content(roles=["public"], command="/story plan"), now=NOW + 10))
    cases.append(case("a_forged_signature_is_refused",
                      {ac.AUTH_CONTEXT_KEY: {**claims(), "signature": "0" * 64}}, now=NOW + 10))

    seen: set = set()
    first = content()
    cases.append(case("the_first_use_of_a_nonce_verifies", first, now=NOW + 10, seen=seen))
    cases.append(case("the_same_nonce_twice_is_refused", first, now=NOW + 10, seen=seen))

    # --- boundaries -------------------------------------------------------
    cases.append(case("exactly_at_the_expiry_threshold_verifies", content(), now=NOW + 120 + 30))
    cases.append(case("one_second_past_the_expiry_threshold_is_refused", content(),
                      now=NOW + 120 + 31))
    cases.append(case("exactly_at_the_not_yet_valid_threshold_verifies", content(),
                      now=NOW - 30))
    cases.append(case("one_second_before_the_not_yet_valid_threshold_is_refused", content(),
                      now=NOW - 31))
    cases.append(case("an_expired_context_with_a_bad_signature_reports_expiry_first",
                      {ac.AUTH_CONTEXT_KEY: {**claims(), "signature": "0" * 64}},
                      now=NOW + 400))
    cases.append(case("a_command_with_extra_words_is_not_allowed",
                      content(command="/search find --all"), now=NOW + 10))
    cases.append(case("an_empty_signature_is_refused",
                      {ac.AUTH_CONTEXT_KEY: {**claims(), "signature": ""}}, now=NOW + 10))

    # --- capabilities -----------------------------------------------------
    caps_cases = {
        "the_lead_role_reaches_furthest": ["lead"],
        "unknown_roles_grant_nothing_beyond_the_default": ["nobody"],
        "roles_union_rather_than_sum": ["tester", "lead"],
        "role_names_are_case_tolerant": ["LEAD"],
        "an_empty_role_list_gets_the_default": [],
        "the_wildcard_role_allows_any_command": ["officers"],
    }
    for name, roles in caps_cases.items():
        caps = ac.capabilities_for(roles)
        cases.append({
            "case": name,
            "outcome": "capabilities",
            "capabilities": caps,
            "command_allowed": ac.command_allowed("/story plan", caps),
        })

    # --- serialisation ----------------------------------------------------
    serial_claims = {
        "v": 1,
        "audience": AUDIENCE,
        "command": "/search find",
        "expires_at": NOW + 120,
        "issued_at": NOW,
        "issuer": ISSUER,
        "key_id": "agent-gateway",
        "nonce": "nonce-0000000000000001",
        "parameters": {"query": "who is first", "limit": 3},
        "roles": ["tester"],
        "signed_what": ac.SIGNED_WHAT,
        "subject": "user-1",
        "subject_display": "tester",
        "txn_id": "txn-0001",
    }
    canonical = ac.canonical(serial_claims)
    cases.append({
        "case": "the_canonical_bytes_and_signature",
        "outcome": "serialised",
        "canonical": canonical.decode("utf-8"),
        "sha256": hashlib.sha256(canonical).hexdigest(),
        "signature": hmac.new(KEY, canonical, hashlib.sha256).hexdigest(),
        "contains_scope": ac.SIGNED_WHAT.encode() in canonical,
    })
    without_optional = {k: v for k, v in serial_claims.items() if k != "subject_display"}
    cases.append({
        "case": "the_canonical_bytes_without_an_optional_field",
        "outcome": "serialised",
        "canonical": ac.canonical(without_optional).decode("utf-8"),
        "signature": hmac.new(KEY, ac.canonical(without_optional), hashlib.sha256).hexdigest(),
    })
    cases.append({
        "case": "the_signature_is_excluded_from_the_signed_bytes",
        "outcome": "serialised",
        "equal": ac.canonical({**serial_claims, "signature": "0" * 64}) == canonical,
    })

    json.dump({"now": NOW, "issuer": ISSUER, "audience": AUDIENCE,
               "case_count": len(cases), "cases": cases}, sys.stdout, indent=2, sort_keys=True)
    sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
