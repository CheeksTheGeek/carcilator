#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/amba (workspace member): cargo test + clippy -D warnings; crates/amba-carc (out of workspace): generate its Cargo.toml, clippy.
# Usage: tools/amba/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS, JOBS (cargo -j, default 2), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-2}
JOBS=${JOBS:-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/amba} TMPDIR=${TMPDIR:-/mnt/ssd/carc-ia/x1/tmp}
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/amba-carc/Cargo.toml.in" > "$HERE/crates/amba-carc/Cargo.toml"
cd "$HERE/crates/amba"
taskset -c "$CPUS" cargo test -j"$JOBS" --release "$@"
taskset -c "$CPUS" cargo clippy -j"$JOBS" --release --all-targets -- -D warnings
cd "$HERE/crates/amba-carc"
taskset -c "$CPUS" cargo clippy -j"$JOBS" --release --all-targets -- -D warnings
