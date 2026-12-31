#!/usr/bin/env bash
# The pre-publish gate for the tool image: run it, without any registry, and check it is what it says.
#
#   scripts/container-smoke.sh <image> <platform>
#
# Each architecture is its own run, and each must pass on its own: linux/arm64 under QEMU is the
# emulated case, and it is a check rather than a formality because the image is a static-ish binary
# that must behave identically on both.
#
# It checks four things: the image carries the committed /.diverge/DIVERGE.md byte for byte, `/register`
# accepts a declaration, the MCP tool list is the one this repository chose to expose, and every
# exposed tool answers a valid call and refuses an invalid one with its own code.
set -euo pipefail
cd "$(dirname "$0")/.."

image=${1:?usage: container-smoke.sh <image> <platform>}
platform=${2:-linux/amd64}
port=${SMOKE_PORT:-18080}
name="diverge-tools-smoke-$$"
committed=crates/diverge-tools-server/.diverge/DIVERGE.md

cleanup() { podman rm --force "$name" >/dev/null 2>&1 || true; }
trap cleanup EXIT

echo "== starting $image for $platform on 127.0.0.1:$port"
# Host networking on purpose: the program binds the container's loopback, because the container proxy
# that is its only real caller sits beside it in that namespace. A published port forwards to the
# container's own address, where nothing listens, so the honest local check is the same shape as the
# deployment: loopback, same namespace, the port named by PORT.
podman run --detach --rm --name "$name" --platform "$platform" \
  --network host --env "PORT=$port" --read-only --tmpfs /tmp "$image" >/dev/null

ready=0
for _ in $(seq 1 120); do
  if (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then ready=1; break; fi
  if ! podman container exists "$name" >/dev/null 2>&1; then break; fi
  sleep 1
done
if [ "$ready" -ne 1 ]; then
  echo "the container never listened on $port" >&2
  podman logs "$name" >&2 || true
  exit 1
fi

failed=0

echo "== /.diverge/DIVERGE.md"
if podman exec "$name" cat /.diverge/DIVERGE.md > /tmp/smoke-diverge.md 2>/dev/null \
   && cmp --silent /tmp/smoke-diverge.md "$committed"; then
  echo "  PASS  the image carries the committed document"
else
  echo "  FAIL  the image's /.diverge/DIVERGE.md is not the committed file"
  failed=1
fi

echo "== registration, the tool list and every tool"
if ! python3 scripts/mcp-smoke.py "$port" "$platform"; then failed=1; fi

if [ "$failed" -ne 0 ]; then
  echo "SMOKE FAILED on $platform" >&2
  podman logs --tail 40 "$name" >&2 || true
  exit 1
fi
echo "SMOKE PASSED on $platform"
