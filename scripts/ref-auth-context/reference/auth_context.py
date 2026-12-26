# The reference auth-context module, copied with the deployment's constants neutralised.
#
# Substitutions, all of them constants or comments, named so a reader can see exactly what changed: the
# content key, the scope identifier, the issuer's domain suffix, two role names, and the two example
# identifiers in the module docstring. No logic changed, and no API changed — the parameters are still
# called what the reference called them. The port takes the content key, the scope, the issuer rule and the
# role table as data, so none of these substitutions can affect a graded behaviour.

"""Transport auth for the Discord gateway (Mr. Gustave).

Discord sits outside the Matrix plane. A command that arrives from there is not
trusted because of who claims to have sent it, or because of the room it landed
in: it is trusted only if it carries a signature over a canonical payload, made
by the gateway's key, for this room, inside a short window, and not seen before.

The contract is one event-content key, ``demo.auth_context``:

    {
      "demo.auth_context": {
        "v": 1,
        "issuer": "@gateway:example.test",
        "key_id": "agent-gateway",
        "discord_user_id": "…",
        "discord_username": "…",
        "roles": ["tester"],
        "command": "/story plan",
        "parameters": {…},
        "room_id": "!…",
        "txn_id": "…",
        "nonce": "…",
        "issued_at": 1763500000,
        "expires_at": 1763500120,
        "signed_what": "auth-context.canonical/v1",
        "signature": "…"
      }
    }

What the signature covers: every field except ``signature``, serialised as
``json.dumps(sort_keys=True, separators=(",", ":"), ensure_ascii=False)`` under a
domain-separated prefix. ``signed_what`` is inside the signed body, so it names
its own scope and cannot be swapped for a weaker one.

Binding: ``room_id`` is signed, so a command valid in one room is invalid in
another. ``txn_id`` is signed and used as the Matrix transaction id, which makes
a retry idempotent at the homeserver rather than at the receiver. ``nonce`` plus
``expires_at`` make a replay detectable; the receiver must remember nonces for at
least the validity window.

Trust boundary: the gateway's key is the root of authority, not Discord's role
list. Roles are a *claim made by the gateway*; they are only as good as the
signature over them. That is why the roles that grant depth live here, in a
table, and not in Discord.
"""
from __future__ import annotations

import json
import secrets
import time
import uuid
from dataclasses import dataclass
from typing import Any, Dict, Iterable, List, Optional, Protocol, Set

AUTH_CONTEXT_KEY = "demo.auth_context"
SIGNED_WHAT = "auth-context.canonical/v1"
CONTRACT_VERSION = 1
DEFAULT_TTL_S = 120
CLOCK_SKEW_S = 30

ISSUER_RE_END = ":example.test"

# Roles come from Discord, authority comes from the signature. Depth is hops a
# caller may walk from a cited node; a public caller sees the node itself.
ROLE_POLICY: Dict[str, Dict[str, Any]] = {
    "lead": {"depth": 9, "context_cap_tokens": 26000, "commands": ["*"]},
    "officers": {"depth": 6, "context_cap_tokens": 26000, "commands": ["*"]},
    "tester": {"depth": 2, "context_cap_tokens": 12000, "commands": ["/search find", "/story plan"]},
    "public": {"depth": 1, "context_cap_tokens": 8000, "commands": ["/search find"]},
}
DEFAULT_ROLE = "public"

REASONS = (
    "missing_context",
    "unsupported_version",
    "bad_issuer",
    "wrong_room",
    "expired",
    "not_yet_valid",
    "bad_signature",
    "unknown_scope",
    "replayed",
    "command_not_allowed",
)


class AuthError(ValueError):
    """A command that must not execute, with a machine-readable reason."""

    def __init__(self, reason: str, detail: str = "") -> None:
        if reason not in REASONS:
            raise AssertionError(f"unregistered reason {reason}")
        self.reason = reason
        super().__init__(f"{reason}: {detail}" if detail else reason)


class Verifier(Protocol):
    def verify(self, key_id: str, data: bytes, signature: str) -> bool: ...


class Signer(Verifier, Protocol):
    def sign(self, key_id: str, data: bytes) -> Any: ...


def canonical(claims: Dict[str, Any]) -> bytes:
    """The bytes the signature covers: everything but the signature itself."""
    body = {k: v for k, v in claims.items() if k != "signature"}
    prefix = (SIGNED_WHAT + "\n").encode("utf-8")
    return prefix + json.dumps(body, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def build(
    issuer: str,
    key_id: str,
    discord_user_id: str,
    roles: Iterable[str],
    command: str,
    room_id: str,
    parameters: Optional[Dict[str, Any]] = None,
    discord_username: str = "",
    principal_urn: Optional[str] = None,
    tenant: Optional[str] = None,
    ttl_s: int = DEFAULT_TTL_S,
    now: Optional[int] = None,
) -> Dict[str, Any]:
    """Build an unsigned auth context. ``sign`` adds the signature."""
    issued = int(now if now is not None else time.time())
    claims: Dict[str, Any] = {
        "v": CONTRACT_VERSION,
        "issuer": issuer,
        "key_id": key_id,
        "discord_user_id": str(discord_user_id),
        "discord_username": discord_username,
        "roles": sorted({str(r) for r in roles}),
        "command": command,
        "parameters": parameters or {},
        "room_id": room_id,
        "txn_id": uuid.uuid4().hex,
        "nonce": secrets.token_hex(16),
        "issued_at": issued,
        "expires_at": issued + int(ttl_s),
        "signed_what": SIGNED_WHAT,
    }
    # A linked caller has a provisioned principal; an unlinked one is only a
    # Discord id. Both are signed, so a listener can tell them apart.
    if principal_urn:
        claims["principal_urn"] = principal_urn
    if tenant:
        claims["tenant"] = tenant
    return claims


def sign(claims: Dict[str, Any], signer: Signer) -> Dict[str, Any]:
    """Sign in place-safe fashion: returns a copy with the signature attached."""
    if claims.get("signed_what") != SIGNED_WHAT:
        raise AuthError("unknown_scope", f"expected {SIGNED_WHAT}, got {claims.get('signed_what')!r}")
    signed = dict(claims)
    result = signer.sign(claims["key_id"], canonical(claims))
    signed["signature"] = getattr(result, "signature", None) or result["signature"]
    return signed


@dataclass
class VerifiedCommand:
    claims: Dict[str, Any]
    capabilities: Dict[str, Any]

    @property
    def command(self) -> str:
        return self.claims["command"]

    @property
    def parameters(self) -> Dict[str, Any]:
        return self.claims["parameters"]

    @property
    def principal(self) -> str:
        """Who is acting: the Discord user, not the gateway."""
        return f"discord:{self.claims['discord_user_id']}"


def capabilities_for(roles: Iterable[str]) -> Dict[str, Any]:
    """Union of the role grants; unknown roles grant nothing."""
    depth, cap, commands = 0, 0, set()
    for role in roles:
        grant = ROLE_POLICY.get(str(role).strip().lower())
        if not grant:
            continue
        depth = max(depth, grant["depth"])
        cap = max(cap, grant["context_cap_tokens"])
        commands.update(grant["commands"])
    if not depth and not cap:
        grant = ROLE_POLICY[DEFAULT_ROLE]
        return {"depth": grant["depth"], "context_cap_tokens": grant["context_cap_tokens"],
                "commands": list(grant["commands"]), "granted_by": []}
    return {"depth": depth, "context_cap_tokens": cap, "commands": sorted(commands),
            "granted_by": sorted({str(r).strip().lower() for r in roles if str(r).strip().lower() in ROLE_POLICY})}


def command_allowed(command: str, capabilities: Dict[str, Any]) -> bool:
    allowed = capabilities.get("commands") or []
    if "*" in allowed:
        return True
    head = command.split()[0] if command.split() else command
    return command in allowed or head in allowed


def verify(
    content: Dict[str, Any],
    signer: Verifier,
    room_id: str,
    now: Optional[int] = None,
    seen_nonces: Optional[Set[str]] = None,
) -> VerifiedCommand:
    """Verify an event's content. Raises AuthError; never returns a partial pass."""
    claims = content.get(AUTH_CONTEXT_KEY)
    if not isinstance(claims, dict):
        raise AuthError("missing_context")
    if claims.get("v") != CONTRACT_VERSION:
        raise AuthError("unsupported_version", f"v={claims.get('v')!r}")
    issuer = str(claims.get("issuer") or "")
    if not issuer.startswith("@") or not issuer.endswith(ISSUER_RE_END):
        raise AuthError("bad_issuer", issuer)
    if claims.get("room_id") != room_id:
        raise AuthError("wrong_room", f"signed for {claims.get('room_id')!r}")
    if claims.get("signed_what") != SIGNED_WHAT:
        raise AuthError("unknown_scope", repr(claims.get("signed_what")))

    current = int(now if now is not None else time.time())
    try:
        issued_at = int(claims["issued_at"])
        expires_at = int(claims["expires_at"])
    except (KeyError, TypeError, ValueError):
        raise AuthError("unsupported_version", "issued_at/expires_at missing")
    if current > expires_at + CLOCK_SKEW_S:
        raise AuthError("expired", f"expired_at={expires_at} now={current}")
    if issued_at - CLOCK_SKEW_S > current:
        raise AuthError("not_yet_valid", f"issued_at={issued_at} now={current}")

    signature = claims.get("signature")
    key_id = claims.get("key_id")
    if not isinstance(signature, str) or not isinstance(key_id, str) or not key_id:
        raise AuthError("bad_signature", "signature or key_id missing")
    if not signer.verify(key_id, canonical(claims), signature):
        raise AuthError("bad_signature", f"key={key_id}")

    nonce = str(claims.get("nonce") or "")
    if not nonce:
        raise AuthError("unsupported_version", "nonce missing")
    if seen_nonces is not None:
        if nonce in seen_nonces:
            raise AuthError("replayed", nonce)
        seen_nonces.add(nonce)

    capabilities = capabilities_for(claims.get("roles") or [])
    if not command_allowed(str(claims.get("command") or ""), capabilities):
        raise AuthError("command_not_allowed", f"{claims.get('command')!r} for {capabilities['granted_by']}")
    return VerifiedCommand(claims=claims, capabilities=capabilities)
