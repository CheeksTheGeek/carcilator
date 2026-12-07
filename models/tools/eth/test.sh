#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/eth (workspace member): cargo test + clippy -D warnings; crates/eth-carc (out of workspace): generate its Cargo.toml, clippy; then the generated
# files (shell declarations, schedule include) are checked to generate. Every count is printed; a run that executed nothing exits 1.
# Usage: tools/eth/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS (taskset list, default 1-15,17-31), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/eth} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/eth/tmp}
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/eth-carc/Cargo.toml.in" > "$HERE/crates/eth-carc/Cargo.toml"
cd "$HERE"
LOG=$TMPDIR/eth_test.log
taskset -c "$CPUS" cargo test --release -j4 -p eth "$@" 2>&1 | tee "$LOG"
N=$(grep -E '^test result: ok\.' "$LOG" | sed -E 's/.* ([0-9]+) passed.*/\1/' | paste -sd+ | bc)
[ "${N:-0}" -gt 0 ] || { echo "eth tests: nothing ran: failing"; exit 1; }
echo "eth tests passed: $N"
taskset -c "$CPUS" cargo clippy -j4 -p eth --all-targets -- -D warnings
cd "$HERE/crates/eth-carc"
taskset -c "$CPUS" cargo clippy -j4 --all-targets -- -D warnings
python3 -I "$HERE/tools/eth/gen_shell.py" --out "$TMPDIR/shell_check.sv" --sched "$TMPDIR/eth_sched_check.svh" --mdio "$TMPDIR/eth_mdio_check.svh"
python3 -I "$HERE/tools/eth/gen_ml.py" --check
echo "eth: all gates passed"
