#!/bin/bash
# Runs `cargo test` on Linux (native architecture) in the same Alpine/musl toolchain as the release builds, so the
# host only needs git and Docker. Cargo's registry and target directory persist in Docker volumes.
#
# Usage: scripts/test_linux.sh [cargo test arguments]
set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repo_root"
docker info >/dev/null 2>&1 || { echo "error: docker is not running" >&2; exit 1; }
[[ -d crates/jpegli-sys/vendor/jpegli ]] || scripts/fetch_jpegli.sh

docker build -q -f docker/linux-build.Dockerfile --target toolchain -t imgcompress-linux-toolchain . >/dev/null
docker run --rm -i \
  -v "$repo_root":/src -w /src \
  -v imgcompress-cargo-registry:/usr/local/cargo/registry \
  -v imgcompress-test-target:/target -e CARGO_TARGET_DIR=/target \
  imgcompress-linux-toolchain \
  sh -c 'apk add -q --no-cache gifsicle && exec cargo test --locked --target "$(rustc -vV | sed -n "s/^host: //p")" "$@"' sh "$@"
