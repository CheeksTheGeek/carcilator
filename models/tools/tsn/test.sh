#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/tsn (workspace member): cargo test + clippy -D warnings; crates/tsn-carc (out of workspace): generate its Cargo.toml, clippy; then the generated
# files (shell declarations, schedule include) are checked to generate. Every count is printed; a run that executed nothing exits 1.
# Usage: tools/tsn/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS (taskset list, default 1-15,17-31), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/tsn} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/tsn/tmp}
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/tsn-carc/Cargo.toml.in" > "$HERE/crates/tsn-carc/Cargo.toml"
cd "$HERE"
LOG=$TMPDIR/tsn_test.log
taskset -c "$CPUS" cargo test --release -j4 -p tsn "$@" 2>&1 | tee "$LOG"
N=$(grep -E '^test result: ok\.' "$LOG" | sed -E 's/.* ([0-9]+) passed.*/\1/' | paste -sd+ | bc)
[ "${N:-0}" -gt 0 ] || { echo "tsn tests: nothing ran: failing"; exit 1; }
echo "tsn tests passed: $N"
taskset -c "$CPUS" cargo clippy -j4 -p tsn --all-targets -- -D warnings
cd "$HERE/crates/tsn-carc"
taskset -c "$CPUS" cargo clippy -j4 --all-targets -- -D warnings
python3 -I "$HERE/tools/tsn/gen_shell.py" --out "$TMPDIR/shell_check.sv" --sched "$TMPDIR/tsn_sched_check.svh"
python3 -I "$HERE/tools/tsn/gen_seeds.py" --check
python3 -I "$HERE/tools/tsn/gen_mutation_targets.py" --check
echo "tsn: all gates passed"
