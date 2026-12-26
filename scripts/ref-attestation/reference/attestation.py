# The reference attestation module, copied with the deployment's vocabulary neutralised.
#
# Substitutions, all constants or comments and all named here: the actor id prefix in the regex, the
# context extension IRI, the activity id prefix, the signature scope, the signature block's custody kind,
# and the prose that named the producer, the artifact store, the contract family and the identity
# provider. No logic changed and no function signature changed. The port takes the id prefix, the context,
# the actor rule, the address rule and the scope as data, so none of these can affect a graded behaviour.

"""The attestation edge: render an act as an activity record citing an artifact.

The producer does not originate the record. The artifact is the record — signed by
the artifact store's platform key, with ``signed_what`` declaring what
the signature covers. The activity is the citation that makes the record visible
and addressable in chat.

That division is deliberate: an activity whose object is not a content-addressed
artifact is a claim, not an attestation. So ``build_activity`` refuses anything
that is not ``artifact://sha256/<digest>``. If someone needs to attest to
something the artifact store does not hold, they must put it in the artifact store first; the
alternative is a second, unsignable record of the same act, which is exactly the
parallel ledger this design exists to avoid.

The activity itself is signed only when a signing key is given. The signature
travels in the message content, beside the verbatim activity — never inside it,
because a signature inside the bytes it signs is a contradiction. It declares
what it covers (`activity.canonical/v1`), so a verifier reconstructs the
same bytes instead of guessing at them.
"""
from __future__ import annotations

import re
import json
import uuid
from datetime import datetime, timezone
from typing import Any, Dict, Iterable, Optional

from .loom import validate_against_loom_contract

# The activity contract's type enum. ``Flag`` is how drift or harm surfaces for attention.
ACTIVITY_TYPES = frozenset(
    {"Create", "Update", "Delete", "Undo", "Offer", "Accept", "Reject", "Move", "Flag"}
)

ARTIFACT_RE = re.compile(r"^artifact://sha256/[0-9a-f]{64}$")

# The participant id is the fleet's, not an identity provider's subject and not a host-bearing IRI.
ACTOR_RE = re.compile(r"^example:agent:[a-z0-9][a-z0-9._-]*$")

CONTEXT: list[Any] = [
    "https://www.w3.org/ns/activitystreams",
    {"ext": "urn:example:ext:"},
]


def _utc_now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds").replace("+00:00", "Z")


def build_activity(
    *,
    actor: str,
    artifact: str,
    activity_type: str = "Create",
    target: Optional[str] = None,
    published: Optional[str] = None,
    activity_id: Optional[str] = None,
    to: Optional[Iterable[str]] = None,
    cc: Optional[Iterable[str]] = None,
) -> Dict[str, Any]:
    """Build an activity record that cites an artifact.

    Raises ValueError on anything that would not be an attestation: an actor
    that is not a participant id, an object that is not a content address, an
    unknown activity type.
    """
    if not ACTOR_RE.match(actor or ""):
        raise ValueError(
            f"actor must be a participant id 'example:agent:<slug>', got {actor!r} "
            "(the participant id is the fleet's, not an identity provider's subject)"
        )
    if not ARTIFACT_RE.match(artifact or ""):
        raise ValueError(
            f"object must be a content-addressed artifact 'artifact://sha256/<64 hex>', "
            f"got {artifact!r}; put the evidence in the artifact store rather than citing a claim"
        )
    if activity_type not in ACTIVITY_TYPES:
        raise ValueError(
            f"unknown activity type {activity_type!r}; expected one of {sorted(ACTIVITY_TYPES)}"
        )

    activity: Dict[str, Any] = {
        "@context": CONTEXT,
        "id": activity_id or f"urn:example:activity:{uuid.uuid4()}",
        "type": activity_type,
        "actor": actor,
        "object": artifact,
        "published": published or _utc_now(),
    }
    if target:
        activity["target"] = target
    if to:
        activity["to"] = list(to)
    if cc:
        activity["cc"] = list(cc)
    return activity


def validate_activity(activity: Dict[str, Any]) -> None:
    """Raise ValueError if the activity does not conform to the activity contract."""
    errors = validate_against_loom_contract("activity", activity)
    if errors:
        raise ValueError("Activity failed contract conformance:\n" + "\n".join(errors))


def assert_is_attestation(activity: Dict[str, Any]) -> None:
    """Raise ValueError unless this activity is a citation of evidence.

    Applied to activities built elsewhere (or handed in by a caller): schema
    conformance alone would accept an activity pointing at a web page.
    """
    if not ARTIFACT_RE.match(str(activity.get("object", ""))):
        raise ValueError(
            f"object must be a content-addressed artifact 'artifact://sha256/<64 hex>', "
            f"got {activity.get('object')!r}; put the evidence in the artifact store rather than citing a claim"
        )
    if not ACTOR_RE.match(str(activity.get("actor", ""))):
        raise ValueError(
            f"actor must be a participant id 'example:agent:<slug>', got {activity.get('actor')!r}"
        )
    if activity.get("type") not in ACTIVITY_TYPES:
        raise ValueError(f"unknown activity type {activity.get('type')!r}")


def build_and_validate(**kwargs: Any) -> Dict[str, Any]:
    activity = build_activity(**kwargs)
    validate_activity(activity)
    return activity


def artifact_digest(artifact: str) -> str:
    """Return the sha256 hex digest from an artifact reference."""
    if not ARTIFACT_RE.match(artifact or ""):
        raise ValueError(f"not an artifact reference: {artifact!r}")
    return artifact.rsplit("/", 1)[-1]


# ---------------------------------------------------------------- signing

# Declared so a verifier never has to guess what the signature covers. A
# signature whose scope is implicit is a signature you cannot check.
SIGNED_WHAT = "activity.canonical/v1"


def canonical_activity(activity: Dict[str, Any]) -> bytes:
    """The bytes a signer signs and a verifier must reconstruct exactly."""
    return json.dumps(
        activity, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")


def signature_block(key_id: str, signature: str, key_version: int | None = None) -> Dict[str, Any]:
    """The block published beside the activity (never inside it)."""
    block: Dict[str, Any] = {
        "type": "hmac-sha256",
        "key_id": key_id,
        "value": signature,
        "signed_what": SIGNED_WHAT,
    }
    if key_version is not None:
        block["key_version"] = key_version
    return block


def verify_attestation(activity: Dict[str, Any], signature: Dict[str, Any], verifier) -> bool:
    """Check a signature block against the canonical activity.

    `verifier` is anything with ``verify(key_id, data, signature)`` — the same
    interface the transit client already exposes.
    """
    if signature.get("signed_what") != SIGNED_WHAT:
        raise ValueError(
            f"signature covers {signature.get('signed_what')!r}, not {SIGNED_WHAT!r}; "
            "refusing to guess at the canonical form"
        )
    return bool(
        verifier.verify(
            key_id=signature["key_id"],
            data=canonical_activity(activity),
            signature=signature["value"],
        )
    )
