#!/usr/bin/env python3
"""Reference identifier classification, extracted from loom `scripts/validate_identifiers.py`.

`Registry`, `dialect_error`, `in_scope`, `match_prefix` and `classify` are copied unchanged from
loom@main. `HardenedRegistry` below them is **the one deliberate difference**: it takes the subject
root from the registry's `subject_prefix` field instead of hard-coding the estate's root, because a
public crate cannot carry that name. The Rust port implements `HardenedRegistry`'s behaviour.

Why a copy exists in this repo: the Rust port is graded against *this*, not against my reading of the
registry prose. When the estate's classifier changes, this file changes in the same PR as the port
and the vectors are regenerated, so a divergence is visible instead of silent.

    python3 scripts/ref-identifiers.py --registry tests/vectors/registry-synthetic.json \\
        --tokens tests/vectors/tokens.json
"""

import argparse
import json
import re


class Registry:
    def __init__(self, data: dict):
        self.data = data
        self.status = data.get("status", "draft")
        self.prefixes = [
            {
                "prefix": e["prefix"],
                "pattern": re.compile(e["pattern"]),
                "class": e.get("class"),
                "authority": e.get("authority_repo"),
                "status": e.get("status", "active"),
                "entry": e,
            }
            for e in data.get("prefixes", [])
        ]
        self.prefixes.sort(key=lambda p: -len(p["prefix"]))
        self.sub_grammars = [
            {"kind": g["kind"], "pattern": re.compile(g["pattern"]), "example": g.get("example"),
             "authority": p["authority"], "prefix": p["prefix"]}
            for p in self.prefixes for g in p["entry"].get("kind_grammars", [])
        ]
        self.platforms = {}
        for p in self.prefixes:
            if p["prefix"] == "urn:hal:":
                for e in p["entry"].get("platforms", []):
                    self.platforms[e["platform"]] = e
        self.prohibited = data.get("prohibited_prefixes", [])
        self.xrules = data.get("cross_reference_rules", [])
        self.watch = [p["prefix"] for p in self.prefixes] + [b["prefix"] for b in self.prohibited]

    def dialect_error(self, token: str):
        if not token.startswith("urn:hal:"):
            return None
        parts = token.split(":")
        if len(parts) < 5:
            return None
        dialect = parts[2]
        if dialect in self.platforms:
            return None
        return ("error", "I6/UNREGISTERED-DIALECT",
                f"platform dialect '{dialect}' is not in this registry's urn:hal `platforms` vocabulary. "
                "Registration precedes use (I6).")

    def in_scope(self, token: str) -> bool:
        return any(token.startswith(p) for p in self.watch)

    def match_prefix(self, token: str):
        for p in self.prefixes:
            if token.startswith(p["prefix"]):
                return p
        return None

    def classify(self, token: str):
        """-> (verdict, code, detail). verdict: ok | error | warning | info"""
        for p in self.prefixes:
            if token == p["prefix"] or token == p["prefix"].rstrip("/:"):
                return "info", "DECLARATION", f"mentions the registered prefix '{p['prefix']}' (authority: {p['authority']})"
            root = p["entry"].get("declaration_pattern")
            if root and re.match(root, token):
                return "info", "DECLARATION", f"declares a namespace root under '{p['prefix']}' (authority: {p['authority']})"
        p = self.match_prefix(token)
        if p is not None:
            if p["pattern"].match(token):
                err = self.dialect_error(token)
                if err is not None:
                    return err
                return "ok", None, p
            for g in self.sub_grammars:
                if g["prefix"] == p["prefix"] and g["pattern"].match(token):
                    err = self.dialect_error(token)
                    if err is not None:
                        return err
                    return "ok", None, p
            sub = [g["kind"] for g in self.sub_grammars if g["prefix"] == p["prefix"]]
            return ("error", "I6/PATTERN",
                    f"prefix '{p['prefix']}' is registered but the token does not match its declared pattern "
                    f"{p['entry']['pattern']}"
                    + (f" or any declared kind sub-grammar {sub}" if sub else "")
                    + f" (authority: {p['authority']})")
        for bad in self.prohibited:
            if token.startswith(bad["prefix"]):
                return ("error", "PROHIBITED",
                        f"prohibited prefix '{bad['prefix']}': {bad['reason']} -> use {bad.get('replace_with')}")
        return ("error", "I6/UNREGISTERED",
                "prefix is not registered in Loom. Registration precedes use (I6).")


class HardenedRegistry(Registry):
    """The port's behaviour, which is deliberately stricter than loom's in two places.

    loom's `dialect_error` and its `platforms` population both hard-code one estate root. A public
    crate cannot carry that name, so the Rust port reads the root from the registry's
    `subject_prefix`. This subclass applies exactly that change and nothing else, so the vectors it
    produces are the ones the port must reproduce.

    The estate's implementation is untouched above: `Registry` remains a verbatim copy, and the diff
    is visible as this class plus the `HardenedRegistry` use in `main()`.
    """

    def __init__(self, data: dict):
        super().__init__(data)
        root = data.get("subject_prefix")
        self.platforms = {}
        for p in self.prefixes:
            if p["prefix"] == root:
                for entry in p["entry"].get("platforms", []):
                    self.platforms[entry["platform"]] = entry

    def dialect_error(self, token: str):
        root = self.data.get("subject_prefix")
        if not root or not token.startswith(root):
            return None
        parts = token[len(root):].split(":")
        if len(parts) < 3:
            return None
        dialect = parts[0]
        if dialect in self.platforms:
            return None
        return ("error", "I6/UNREGISTERED-DIALECT",
                f"platform dialect '{dialect}' is not in this registry's urn:hal `platforms` vocabulary. "
                "Registration precedes use (I6).")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--registry", required=True)
    parser.add_argument("--tokens", required=True)
    args = parser.parse_args()
    with open(args.registry, encoding="utf-8") as handle:
        registry = HardenedRegistry(json.load(handle))
    with open(args.tokens, encoding="utf-8") as handle:
        tokens = json.load(handle)
    out = []
    for token in tokens:
        verdict, code, detail = registry.classify(token)
        out.append({
            "token": token,
            "verdict": verdict,
            "code": code,
            # classify() returns the prefix entry itself on success; name it so the vector can
            # check that the *longest* matching prefix won, not merely that something matched.
            "prefix": detail["prefix"] if verdict == "ok" else None,
        })
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()
