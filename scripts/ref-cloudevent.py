#!/usr/bin/env python3
"""The reference oracle for `crates/cloudevent-sign`.

The functions below are copied **unchanged** from the reference implementation's
lifecycle-emission module (`Event`, `to_cloudevent`, `canonical_json`, `sign_event`,
`verify_event`). They are not edited to suit the port: the port is graded against
what they produce. The module's own path is not reproduced here: it names the product
the module lives in, and this repository is public. The only thing this script adds is a way to pin the two values
the reference reads from the ambient world — the wall clock and the event id — so a
vector can name them instead of hoping.

The reference's network sinks (`WebhookSink`, `TransitSigner`) and its secret-store
key vending (`organ_signing_key`) are deliberately not vendored: they are I/O
against services this workspace cannot reach, and the port puts them behind traits
instead. What is vendored is the byte-producing core, which is what a signature
covers.

Usage:
    python3 scripts/ref-cloudevent.py --list
    python3 scripts/ref-cloudevent.py --fixture created        # one vector, as JSON
    python3 scripts/ref-cloudevent.py --emit-dir DIR           # every vector into DIR
"""

from __future__ import annotations

import argparse
import hashlib
import hmac
import json
import sys
import types
import uuid
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

# --------------------------------------------------------------------------- #
# reference, copied unchanged
# --------------------------------------------------------------------------- #


@dataclass(frozen=True)
class Event:  # noqa: D101 - copied
    name: str
    outcome: str
    tenant: str
    system: str
    procedure: str
    detail: str | None = None
    data: dict[str, Any] = field(default_factory=dict)

    def line(self) -> str:
        parts = [self.tenant, self.system, self.procedure, self.outcome, self.name]
        if self.detail:
            parts.append(self.detail.replace("\t", " ").replace("\n", " "))
        return "\t".join(parts)


# The one edit to the copied function below: its default source prefix was estate vocabulary, spelled
# `/<prefix>/<tenant>/<system>`. A public repository cannot carry that name, and this harness always passes
# `source` explicitly, so the substitute is never taken — but leaving the original there would ship the
# name in a file nobody reads closely. Behaviour is unchanged; the substitute is named here, once.
DEFAULT_SOURCE_PREFIX = "/events/"


def to_cloudevent(
    event: Event, *, source: str | None = None, event_id: str | None = None
) -> dict:
    return {
        "specversion": "1.0",
        "id": event_id or uuid.uuid4().hex,
        "source": source or f"{DEFAULT_SOURCE_PREFIX}{event.tenant}/{event.system}",
        "type": event.name,
        "time": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "subject": event.procedure,
        "datacontenttype": "application/json",
        "data": {
            **{k: v for k, v in (event.data or {}).items()},
            "outcome": event.outcome,
            "tenant": event.tenant,
            "system": event.system,
            "procedure": event.procedure,
            "detail": event.detail,
        },
    }


def canonical_json(envelope: dict) -> bytes:
    return json.dumps(envelope, sort_keys=True, separators=(",", ":")).encode("utf-8")


def sign_event(envelope: dict, key: bytes) -> str:
    return hmac.new(key, canonical_json(envelope), hashlib.sha256).hexdigest()


def verify_event(envelope: dict, key: bytes, signature: str) -> bool:
    expected = sign_event(envelope, key)
    return hmac.compare_digest(expected, signature)


# --------------------------------------------------------------------------- #
# the two ambient values, pinned so a vector can name them
# --------------------------------------------------------------------------- #


class _FixedTime(types.ModuleType):
    """Stands in for the `time` module so `to_cloudevent` reads a pinned wall clock."""

    def __init__(self, epoch: int) -> None:
        super().__init__("time")
        self._epoch = epoch

    def gmtime(self) -> int:
        return self._epoch

    def strftime(self, fmt: str, value: int) -> str:  # noqa: ARG002 - the real format
        import datetime

        stamp = datetime.datetime.fromtimestamp(self._epoch, datetime.UTC)
        return stamp.strftime(fmt)


def _pin(epoch: int) -> None:
    global time  # noqa: PLW0603 - the copied function resolves this name at call time
    time = _FixedTime(epoch)  # type: ignore[assignment]


_FIXED_ID = "fixed-id-0001"
_EPOCH = 1767225600  # 2026-01-01T00:00:00Z
_KEY = b"k" * 32  # zero entropy on purpose: the leak scan has nothing to find

_FIXTURES: dict[str, dict[str, Any]] = {
    # The payload tries to overwrite the tenant the signature is verified against.
    "created": {
        "event": {
            "name": "tenant.namespace.created",
            "outcome": "ok",
            "tenant": "tenant-1",
            "system": "system-a",
            "procedure": "namespace.provision",
            "detail": None,
            "data": {"actor": "user@example.test", "tenant": "forged-tenant"},
        }
    },
    # A failure that carries a reason, and no structured payload at all.
    "failed": {
        "event": {
            "name": "system.provision.failed",
            "outcome": "failed",
            "tenant": "tenant-1",
            "system": "system-b",
            "procedure": "network.provision",
            "detail": "backend refused",
            "data": {},
        }
    },
    # Integers, nested objects and arrays survive canonicalisation untouched.
    "nested": {
        "event": {
            "name": "membership.changed",
            "outcome": "ok",
            "tenant": "tenant-2",
            "system": "system-c",
            "procedure": "membership.sync",
            "detail": "group updated",
            "data": {
                "userId": "user@example.test",
                "groups": ["readers", "writers"],
                "count": 2,
                "nested": {"a": True, "b": None},
            },
        }
    },
}


def vector(name: str) -> dict[str, Any]:
    spec = _FIXTURES[name]
    event = Event(**spec["event"])
    _pin(_EPOCH)
    # The source is passed explicitly, with the same *shape* the reference derives — `/<prefix>/<tenant>/
    # <system>` — because the reference's prefix is estate vocabulary that a public crate cannot carry.
    # Passing it explicitly means the vector still exercises the tenant-scoped URI: the port must derive
    # exactly this string from the prefix `/events/`.
    source = f"/events/{event.tenant}/{event.system}"
    envelope = to_cloudevent(event, source=source, event_id=_FIXED_ID)
    return {
        "fixture": spec["event"],
        "source": f"/events/{event.tenant}/{event.system}",
        "event_id": _FIXED_ID,
        "epoch_seconds": _EPOCH,
        "key": "k" * 32,
        "canonical": canonical_json(envelope).decode("utf-8"),
        "signature": sign_event(envelope, _KEY),
        "line": event.line(),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--fixture")
    parser.add_argument("--emit-dir")
    args = parser.parse_args()

    if args.list:
        for name in _FIXTURES:
            print(name)
        return 0
    if args.emit_dir:
        out = Path(args.emit_dir)
        out.mkdir(parents=True, exist_ok=True)
        for name in _FIXTURES:
            (out / f"{name}.json").write_text(
                json.dumps(vector(name), indent=2, sort_keys=True) + "\n", encoding="utf-8"
            )
        print(f"wrote {len(_FIXTURES)} vectors to {out}")
        return 0
    if args.fixture:
        if args.fixture not in _FIXTURES:
            print(f"unknown fixture: {args.fixture}", file=sys.stderr)
            return 2
        print(json.dumps(vector(args.fixture), indent=2, sort_keys=True))
        return 0
    parser.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
