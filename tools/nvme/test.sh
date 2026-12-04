#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/nvme (workspace member): cargo test + clippy -D warnings; crates/nvme-carc (out of workspace): generate its Cargo.toml (and the
# crates it links), clippy. Exits 1 when no test ran.
# Usage: tools/nvme/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS, TMPDIR.
set -euo pipefail
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/nvme} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/nvme/tmp} CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p "$TMPDIR"
for c in pcie4-carc xdma-carc nvme-carc; do
  sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"
done
cd "$HERE/crates/nvme"
LOG=$(mktemp "$TMPDIR/nvme-test.XXXXXX")
trap 'rm -f "$LOG"' EXIT
taskset -c "$CPUS" cargo test -j4 --release "$@" 2>&1 | tee "$LOG"
passed=$(grep -E '^test result: ok' "$LOG" | sed -E 's/.* ([0-9]+) passed.*/\1/' | awk '{s+=$1} END {print s+0}')
[ "$passed" -gt 0 ] || { echo "no test ran: failing"; exit 1; }
echo "tests passed: $passed"
taskset -c "$CPUS" cargo clippy -j4 --release --all-targets -- -D warnings
cd "$HERE/crates/nvme-carc"
taskset -c "$CPUS" cargo clippy -j4 --release --all-targets -- -D warnings
