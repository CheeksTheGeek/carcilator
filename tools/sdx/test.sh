#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/sdx (workspace member): cargo test + clippy -D warnings; crates/sdx-carc (out of workspace): generate its Cargo.toml, clippy.
# Usage: tools/sdx/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS, TMPDIR, JOBS.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/sdx} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/sdx} CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/sdx-carc/Cargo.toml.in" > "$HERE/crates/sdx-carc/Cargo.toml"
cd "$HERE/crates/sdx"
taskset -c "$CPUS" cargo test -j"${JOBS:-4}" --release "$@"
taskset -c "$CPUS" cargo clippy -j"${JOBS:-4}" --release --all-targets -- -D warnings
cd "$HERE/crates/sdx-carc"
taskset -c "$CPUS" cargo clippy -j"${JOBS:-4}" --release --all-targets -- -D warnings
