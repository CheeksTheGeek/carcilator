#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Shared environment and helpers of tools/oss/<name>.sh (sourced, not run). Third-party code is cloned under $OSS (outside the
# repository) at a pinned commit and is never committed; build scripts of a clone are read before they are run (docs/ref/oss-*.md
# records what was inspected).
# Env: OSS (clone root), CARC / CARC_SRC (the Carcilator binary and the source tree it was built from), CPUS (taskset list),
#      CARGO_TARGET_DIR, CARCILATOR_TARGET_ROOT, TMPDIR.
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
OSS=${OSS:-/mnt/bulk/carc-scratch-models/oss}
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/oss}
export CARCILATOR_TARGET_ROOT=${CARCILATOR_TARGET_ROOT:-/mnt/bulk/carc-target}
export TMPDIR=${TMPDIR:-$OSS}
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
mkdir -p "$OSS"

# oss_clone <name> <url> <commit>: shallow clone at the pinned commit (re-uses an existing clone at that commit).
oss_clone() {
  local name=$1 url=$2 sha=$3 d="$OSS/$1"
  if [ -d "$d/.git" ] && [ "$(git -C "$d" rev-parse HEAD 2>/dev/null)" = "$sha" ]; then return 0; fi
  rm -rf "$d"
  git init -q "$d"
  git -C "$d" remote add origin "$url"
  timeout 600 git -C "$d" fetch -q --depth 1 origin "$sha"
  git -C "$d" checkout -q FETCH_HEAD
  [ "$(git -C "$d" rev-parse HEAD)" = "$sha" ] || { echo "clone of $name is not at $sha"; exit 1; }
}

# oss_shell_crates: generate the Cargo.toml of the foreign-module crates from their templates.
oss_shell_crates() {
  local c
  for c in "$@"; do
    sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"
  done
}
