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
#   - `tests/vectors/`: fixture data is a real HAL-fm document; the point is that the crate handles
#     it without being taught the name.
#   - any line carrying `id-contract: mention`, the estate's own marker for a documented mention: a
#     comment that names a prefix in order to explain why the crate must not hardcode it.
set -euo pipefail
cd "$(dirname "$0")/.."

ORGANS='mnemosyne|criterium|reliquary|arachnoid|dura|pia|thought-machine|erpnext|hal-fm'
ALLOWED='reliquary\.canonical/v1|reliquary\.artifact-manifest/v[0-9]|naming-check'

status=0
while IFS= read -r file; do
  case "$file" in
    */tests/vectors/*) continue ;;
  esac
  hits=$(grep -nEi "$ORGANS|urn:(hal|tm):" "$file" | grep -Ev "$ALLOWED" | grep -v 'id-contract: mention' || true)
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
