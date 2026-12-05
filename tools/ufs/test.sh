#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/ufs (workspace member): cargo test + clippy -D warnings; crates/ufs-carc (out of workspace): generate its Cargo.toml, clippy.
# Exits 1 when no test ran.
# Usage: tools/ufs/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS, TMPDIR.
set -euo pipefail
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/ufs} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ufs/tmp} CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ufs-carc/Cargo.toml.in" > "$HERE/crates/ufs-carc/Cargo.toml"
cd "$HERE/crates/ufs"
LOG=$(mktemp "$TMPDIR/ufs-test.XXXXXX")
trap 'rm -f "$LOG"' EXIT
taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) -- cargo test -j4 --release "$@" 2>&1 | tee "$LOG"
passed=$(grep -E '^test result: ok' "$LOG" | sed -E 's/.* ([0-9]+) passed.*/\1/' | awk '{s+=$1} END {print s+0}')
[ "$passed" -gt 0 ] || { echo "no test ran: failing"; exit 1; }
echo "tests passed: $passed"
taskset -c "$CPUS" cargo clippy -j4 --release --all-targets -- -D warnings
cd "$HERE/crates/ufs-carc"
CARGO_TARGET_DIR=${UFS_CARC_TARGET:-/mnt/bulk/carc-target/ufs-carc} taskset -c "$CPUS" cargo clippy -j4 --release --all-targets -- -D warnings
