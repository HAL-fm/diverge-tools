#!/usr/bin/env python3
"""The reference packet builder and token estimate, extracted from neuron `infradom/segment.py`.

`estimate_tokens`, `Policy`, `SegmentRequest`, `build_context_packet` and `_packet_text` are copied
unchanged from neuron@main. The CLI at the bottom is the only addition.

Why this exists: the Rust port must produce the same packet *digest* and the same token estimate as
the reference, and a port that agrees only with itself proves nothing. When neuron's packet changes,
this file and the vectors change in the same PR.

    python3 scripts/ref-segment.py crates/segment-budget/tests/vectors/requests.json
"""

import hashlib
import json
import math
import sys
from dataclasses import dataclass, field
from typing import Any, Dict, List, Optional

CHARS_PER_TOKEN = 4.0
TOKEN_SAFETY = 1.10


def estimate_tokens(text: str) -> Dict[str, Any]:
    raw = max(1, math.ceil(len(text) / CHARS_PER_TOKEN))
    return {"tokens": int(math.ceil(raw * TOKEN_SAFETY)), "method": "chars/4 x1.10"}


@dataclass(frozen=True)
class Policy:
    default_seconds: int = 1800
    max_seconds: int = 3600
    max_tokens: int = 12000
    split_at: float = 0.8
    max_attempts: int = 3


@dataclass
class SegmentRequest:
    story_id: str
    agent: str
    ward: str
    context_cap_tokens: int
    story_state: str = "Running"
    attempt: int = 1
    subject: str = ""
    description: str = ""
    acceptance: List[str] = field(default_factory=list)
    remaining_work: List[str] = field(default_factory=list)
    checkpoint_sha: Optional[str] = None
    branch: Optional[str] = None
    consumed_tokens: int = 0
    elapsed_s: int = 0
    requested_seconds: Optional[int] = None
    requester: Optional[str] = None
    on_behalf_of: Optional[str] = None


def build_context_packet(req: SegmentRequest) -> Dict[str, Any]:
    packet = {
        "story": {
            "id": req.story_id,
            "subject": req.subject,
            "state": req.story_state,
            "attempt": req.attempt,
            "branch": req.branch,
        },
        "acceptance": list(req.acceptance),
        "description": req.description.strip(),
        "remaining_work": list(req.remaining_work),
        "checkpoint": {"sha": req.checkpoint_sha} if req.checkpoint_sha else None,
        "ward": {"name": req.ward, "context_cap_tokens": req.context_cap_tokens},
        "consumed": {"tokens": req.consumed_tokens, "seconds": req.elapsed_s},
    }
    canonical = json.dumps(packet, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    packet["digest"] = "sha256:" + hashlib.sha256(canonical.encode("utf-8")).hexdigest()
    return packet


def _packet_text(packet: Dict[str, Any]) -> str:
    body = {k: v for k, v in packet.items() if k != "digest"}
    return json.dumps(body, sort_keys=False, indent=1, ensure_ascii=False)


def main() -> None:
    with open(sys.argv[1], encoding="utf-8") as handle:
        requests = json.load(handle)
    out = []
    for payload in requests:
        request = SegmentRequest(**payload)
        packet = build_context_packet(request)
        body = _packet_text(packet)
        estimate = estimate_tokens(body)
        out.append({
            "story_id": request.story_id,
            "packet": packet,
            "digest": packet["digest"],
            "body": body,
            "body_chars": len(body),
            "tokens": estimate["tokens"],
            "tokens_method": estimate["method"],
        })
    print(json.dumps(out, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
