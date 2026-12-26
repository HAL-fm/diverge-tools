#!/usr/bin/env bash
# Interim naming check for G1, until `publication-sanitize` (#65) exists.
#
# The rule: a public crate never hardcodes a HAL-fm organ name. It works in generic roles and takes
# the organ names from a naming profile as data. This script is deliberately dumb — it greps the
# crate sources for the names and fails if one appears outside an allowed carrier.
#
# What is allowed to carry an organ name:
#   - `reliquary.canonical/v1` and `reliquary.artifact-manifest/v0`: the rule and schema identifiers,
#     which are the names of the standard the crate implements, not of the estate that authored it.
#   - `crates/canonical-json/tests/vectors/`: those two documents are a real manifest pair from the
#     estate. The point of the crate is that it handles an estate document it was never taught; the
#     exemption is named file by file below rather than granted to a directory, because a directory
#     exemption is how a leak gets in unnoticed. Every other vector in this repository is inert.
#   - any line carrying `id-contract: mention`, the estate's own marker for a documented mention: a
#     comment that names a prefix in order to explain why the crate must not hardcode it.
set -euo pipefail
cd "$(dirname "$0")/.."

ORGANS='mnemosyne|criterium|reliquary|arachnoid|thought-machine|erpnext|hal-fm'
# Short organ names are also ordinary English fragments: `dura` matches `Duration`, `durable` and
# `durability` — including the standard library type every time bound in a Rust crate needs — and `pia`
# matches `pianissimo`. They are matched on word boundaries instead of as substrings, so a real mention
# (`dura`, `dura.api`, `pia-svc`) still fails while `std::time::Duration` does not. A name embedded in a
# longer identifier with an underscore (`dura_organ`) is not caught; that gap is part of why this check is
# interim until `publication-sanitize` (#65) replaces it.
SHORT_ORGANS='dura|pia'
ALLOWED='reliquary\.canonical/v1|reliquary\.artifact-manifest/v[0-9]|naming-check'

# Real estate documents, exempt by name.
exempt() {
  case "$1" in
    crates/canonical-json/tests/vectors/a-as-authored.json) return 0 ;;
    crates/canonical-json/tests/vectors/b-reformatted.json) return 0 ;;
    *) return 1 ;;
  esac
}

status=0
while IFS= read -r file; do
  if exempt "$file"; then continue; fi
  hits=$(
    {
      grep -nEi "$ORGANS|urn:(hal|tm):" "$file" || true
      grep -nEi "\b($SHORT_ORGANS)\b" "$file" || true
    } | grep -Ev "$ALLOWED" | grep -v 'id-contract: mention' || true
  )
  if [ -n "$hits" ]; then
    echo "naming: organ name in $file" >&2
    echo "$hits" >&2
    status=1
  fi
done < <(find crates -name '*.rs' -o -name '*.json' -o -name '*.toml' | sort)

if [ "$status" -ne 0 ]; then
  echo "naming check FAILED: move the name into a naming profile" >&2
else
  echo "naming check clean"
fi
exit "$status"
