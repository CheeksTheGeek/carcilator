#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/ucie (workspace member): generated-file checks, cargo test + clippy -D warnings; crates/ucie-carc (out of workspace): generate its Cargo.toml, clippy; the shell
# generator test; the known-answer and compliance-map checks. Exits 1 when no test ran.
# Usage: tools/ucie/test.sh [cargo test args...]
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS (default 1-15,17-31), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/ucie2} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ucie2} CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ucie-carc/Cargo.toml.in" > "$HERE/crates/ucie-carc/Cargo.toml"
cd "$HERE"
python3 -I tools/ucie/gen_shell.py --out "$TMPDIR/ucie_shell_check.sv"
grep -q 'carc_foreign = "ucie_carc::UcieEnv"' "$TMPDIR/ucie_shell_check.sv"
python3 -I tools/ucie/gen_msgs.py --check
python3 -I tools/ucie/gen_seq.py --check
python3 -I tools/ucie/rule_since.py --check
python3 -I tools/ucie/gen_regs.py --check 2>/dev/null
python3 -I tools/ucie/crc_kat.py
python3 -I tools/ucie/cts_check.py
OUT=$(taskset -c "$CPUS" cargo test -j4 --release -p ucie "$@" 2>&1) || { echo "$OUT" | tail -60; exit 1; }
echo "$OUT" | tail -40
N=$(echo "$OUT" | sed -n 's/^test result: ok\. \([0-9]*\) passed.*/\1/p' | paste -sd+ | bc)
echo "ucie tests passed: ${N:-0}"
[ "${N:-0}" -gt 0 ] || { echo "no test ran"; exit 1; }
taskset -c "$CPUS" cargo clippy -j4 --release -p ucie --all-targets -- -D warnings
cd "$HERE/crates/ucie-carc"
taskset -c "$CPUS" cargo clippy -j4 --release --all-targets -- -D warnings
