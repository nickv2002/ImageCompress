#!/bin/bash
# Runs `cargo test` on Linux (native architecture) in the same Alpine/musl toolchain as the release builds, so the
# host only needs git and Docker. Cargo's registry and target directory persist in Docker volumes, except on a
# Linux host (a shared build box), where the volumes and the toolchain image are removed on exit.
#
# Usage: scripts/test_linux.sh [cargo test arguments]
set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repo_root"
docker info >/dev/null 2>&1 || { echo "error: docker is not running" >&2; exit 1; }
[[ -d crates/jpegli-sys/vendor/jpegli ]] || scripts/fetch_jpegli.sh

cleanup() {
  [[ "$(uname -s)" == Linux ]] || return 0
  docker volume rm imgcompress-cargo-registry imgcompress-test-target >/dev/null 2>&1 || true
  docker rmi imgcompress-linux-toolchain >/dev/null 2>&1 || true
}
trap cleanup EXIT

docker build -q -f docker/linux-build.Dockerfile --target toolchain -t imgcompress-linux-toolchain . >/dev/null
# Static test binaries are large: without debug info and with few parallel links, ld is not OOM-killed.
# The container is root: without DAC_OVERRIDE file permissions apply again, as the "unwritable folder" tests expect.
docker run --rm -i --cap-drop DAC_OVERRIDE \
  -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" -e CARGO_PROFILE_DEV_DEBUG=0 -e CARGO_PROFILE_TEST_DEBUG=0 \
  -v "$repo_root":/src -w /src \
  -v imgcompress-cargo-registry:/usr/local/cargo/registry \
  -v imgcompress-test-target:/target -e CARGO_TARGET_DIR=/target \
  imgcompress-linux-toolchain \
  sh -c 'apk add -q --no-cache gifsicle && exec cargo test --locked --no-fail-fast --target "$(rustc -vV | sed -n "s/^host: //p")" "$@"' sh "$@"
