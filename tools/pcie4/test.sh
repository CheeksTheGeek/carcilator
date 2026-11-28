#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Unit + Rust-level end-to-end tests of crates/pcie4-carc (no simulator): generate its Cargo.toml, cargo test.
# Usage: tools/pcie4/test.sh [cargo test args...]
# Env: JOBS (cargo -j, default 2), PCIE4_TEST_PATH=fast (set by this script for its second run), CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie4-carc/Cargo.toml.in" > "$HERE/crates/pcie4-carc/Cargo.toml"
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/pcie4core-test}
# shell generator: ports + tie-offs of every sample's generated shell re-checked against the ports table, with mutations the
# check must catch (no simulator, seconds)
python3 -I "$HERE/tools/pcie4/test_check_ports.py" "${PCIE4_TMPDIR:-${TMPDIR:-/mnt/bulk/carc-scratch-models/pcie4-test}}/check_ports"
cd "$HERE/crates/pcie4-carc"
# everything on the composed path (default), then the Rust-level tests again on the fast path (the differential harness
# tests/diff_paths.rs runs both paths itself)
taskset -c "$CPUS" cargo test -j${JOBS:-2} --release "$@"
PCIE4_TEST_PATH=fast taskset -c "$CPUS" cargo test -j${JOBS:-2} --release --test pio_rust --test dma_rust --test irq_rust "$@"
