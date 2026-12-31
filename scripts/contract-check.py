#!/usr/bin/env python3
"""Validate a tool contract, and print the digest of one that is valid.

    scripts/contract-check.py path/to/<tool>.json
    scripts/contract-check.py --digest path/to/<tool>.json

This is the only reader of the format `diverge-tool/v1` (see docs/contract-format.md): the contract
repositories run it in CI, the build runs it before embedding a document, and the smoke gate runs it
against the document inside the image. One reading, so a document cannot be valid in one place and
refused in another.

Exit 0 when the document is valid, 1 when it is not, one line per problem.
"""
import json
import re
import sys

FORMAT = "diverge-tool/v1"

REQUIRED = ("contract", "tool", "version", "summary", "input", "output",
            "refusals", "refusal_envelope", "seams", "determinism")
OPTIONAL = ("title", "category", "tags", "notes", "deprecated")

CATEGORY = re.compile(r"^[a-z][a-z0-9-]{0,31}$")
TAG = re.compile(r"^[a-z][a-z0-9-]{0,31}$")

TOOL = re.compile(r"^[a-z][a-z0-9_]{0,63}$")
VERSION = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
CODE = re.compile(r"^[a-z0-9][a-z0-9._-]{0,63}$")


def is_ascii(text):
    return all(ord(character) < 128 for character in text)


def no_floats(value, where, problems):
    """A float anywhere makes the digest unreproducible, so the format has none."""
    if isinstance(value, float):
        problems.append("%s: a float is not allowed in a contract" % where)
    elif isinstance(value, dict):
        for key, member in value.items():
            no_floats(member, "%s.%s" % (where, key), problems)
    elif isinstance(value, list):
        for index, member in enumerate(value):
            no_floats(member, "%s[%d]" % (where, index), problems)


def check_schema(value, where, problems):
    """Structural checks on a schema object. Not a full draft 2020-12 validation: that needs a
    validator, and vendoring one into a contract check would be a second opinion to keep in step."""
    if not isinstance(value, dict):
        problems.append("%s: a schema must be a JSON object" % where)
        return
    if value.get("type") != "object":
        problems.append('%s: a schema must declare "type": "object"' % where)
    properties = value.get("properties")
    if properties is not None and not isinstance(properties, dict):
        problems.append("%s.properties: must be an object" % where)
    required = value.get("required")
    if required is not None:
        if not isinstance(required, list) or not all(isinstance(item, str) for item in required):
            problems.append("%s.required: must be a list of strings" % where)


def check_line(value, where, problems, limit=200):
    if not isinstance(value, str):
        problems.append("%s: must be a string" % where)
        return
    if not value.strip():
        problems.append("%s: must not be empty" % where)
    if not is_ascii(value):
        problems.append("%s: must be ASCII" % where)
    if len(value) > limit:
        problems.append("%s: is %d characters, the limit is %d" % (where, len(value), limit))


def validate(document):
    problems = []
    if not isinstance(document, dict):
        return ["root: a contract is a JSON object"]

    no_floats(document, "root", problems)

    for member in REQUIRED:
        if member not in document:
            problems.append("%s: required, and absent" % member)
    for member in document:
        if member not in REQUIRED and member not in OPTIONAL:
            problems.append("%s: not a member of %s" % (member, FORMAT))

    if document.get("contract") != FORMAT:
        problems.append('contract: must be exactly "%s"' % FORMAT)

    tool = document.get("tool")
    if not isinstance(tool, str) or not TOOL.match(tool):
        problems.append("tool: must match %s" % TOOL.pattern)

    version = document.get("version")
    if not isinstance(version, str) or not VERSION.match(version):
        problems.append("version: must be MAJOR.MINOR.PATCH")

    if "summary" in document:
        check_line(document["summary"], "summary", problems)
    # The picker's members. Optional, because a contract is useful without them; present, because a
    # tool shown as an item in a forge needs something to show and something to sort by.
    if "title" in document:
        check_line(document["title"], "title", problems, limit=60)
    if "category" in document:
        category = document["category"]
        if not isinstance(category, str) or not CATEGORY.match(category):
            problems.append("category: must match %s" % CATEGORY.pattern)
    if "tags" in document:
        tags = document["tags"]
        if not isinstance(tags, list):
            problems.append("tags: must be a list")
        else:
            for index, tag in enumerate(tags):
                if not isinstance(tag, str) or not TAG.match(tag):
                    problems.append("tags[%d]: must match %s" % (index, TAG.pattern))
            if len(tags) != len(set(tags)):
                problems.append("tags: a tag is listed twice")
    if "determinism" in document:
        check_line(document["determinism"], "determinism", problems)
    if "notes" in document:
        check_line(document["notes"], "notes", problems, limit=2000)

    for member in ("input", "output", "refusal_envelope"):
        if member in document:
            check_schema(document[member], member, problems)

    refusals = document.get("refusals")
    if isinstance(refusals, list):
        seen = set()
        for index, entry in enumerate(refusals):
            where = "refusals[%d]" % index
            if not isinstance(entry, dict):
                problems.append("%s: must be an object" % where)
                continue
            extra = set(entry) - {"code", "meaning"}
            if extra:
                problems.append("%s: unexpected members %s" % (where, sorted(extra)))
            code = entry.get("code")
            if not isinstance(code, str) or not CODE.match(code):
                problems.append("%s.code: must match %s" % (where, CODE.pattern))
            elif code in seen:
                problems.append("%s.code: %s is listed twice" % (where, code))
            else:
                seen.add(code)
            check_line(entry.get("meaning", ""), where + ".meaning", problems)
    elif "refusals" in document:
        problems.append("refusals: must be a list")

    seams = document.get("seams")
    if isinstance(seams, list):
        for index, seam in enumerate(seams):
            check_line(seam, "seams[%d]" % index, problems)
    elif "seams" in document:
        problems.append("seams: must be a list")

    deprecated = document.get("deprecated")
    if deprecated is not None:
        if not isinstance(deprecated, dict):
            problems.append("deprecated: must be an object")
        else:
            extra = set(deprecated) - {"since", "use"}
            if extra:
                problems.append("deprecated: unexpected members %s" % sorted(extra))
            if not isinstance(deprecated.get("since"), str) or not VERSION.match(deprecated.get("since", "")):
                problems.append("deprecated.since: must be MAJOR.MINOR.PATCH")
            check_line(deprecated.get("use", ""), "deprecated.use", problems)

    return problems


def digest(document):
    canonical = json.dumps(document, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    import hashlib
    return "sha256:" + hashlib.sha256(canonical.encode("utf-8")).hexdigest()


def main(argv):
    want_digest = "--digest" in argv
    paths = [argument for argument in argv if not argument.startswith("-")]
    if len(paths) != 1:
        print(__doc__.strip().splitlines()[2], file=sys.stderr)
        return 2

    try:
        with open(paths[0], "rb") as handle:
            raw = handle.read()
        document = json.loads(raw.decode("utf-8"))
    except OSError as error:
        print("%s: cannot read: %s" % (paths[0], error), file=sys.stderr)
        return 1
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        print("%s: not UTF-8 JSON: %s" % (paths[0], error), file=sys.stderr)
        return 1

    problems = validate(document)
    if problems:
        for problem in problems:
            print("%s: %s" % (paths[0], problem), file=sys.stderr)
        return 1

    if want_digest:
        print(digest(document))
    else:
        print("%s: valid %s, tool %s v%s, %d refusal codes"
              % (paths[0], FORMAT, document["tool"], document["version"], len(document["refusals"])))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
