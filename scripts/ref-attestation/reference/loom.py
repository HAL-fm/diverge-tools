"""The contract-validation helper the reference imports, reimplemented in ten lines.

The reference's own module imports the estate's whole contract package (pydantic models, a store bus, a
Matrix client). None of that is needed to grade schema conformance, so this package carries the *schema*
— vendored, neutralised, named in the harness header — and the four lines of jsonschema that check it.
The function's contract is the reference's: a list of error strings, empty meaning valid.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any, Dict, List

_SCHEMA = Path(__file__).with_name("activity.schema.json")

_CONTRACTS = {"activity": _SCHEMA}


def validate_against_loom_contract(name: str, instance: Dict[str, Any]) -> List[str]:
    """Validate an instance against a contract schema; returns error strings (empty = valid)."""
    import jsonschema

    schema = json.loads(_CONTRACTS[name].read_text(encoding="utf-8"))
    errors = sorted(
        jsonschema.Draft202012Validator(schema).iter_errors(instance),
        key=lambda error: list(error.path),
    )
    return [
        f"[{'.'.join(str(part) for part in error.path) or 'root'}] {error.message}"
        for error in errors
    ]
