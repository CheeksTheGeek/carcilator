#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Rust-level tests of crates/xdma-carc (no simulator): generate the Cargo.toml files, cargo test.
# Usage: tools/xdma/test.sh [cargo test args...]
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS, PCIE4_TEST_PATH (fast|composed).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie4-carc/Cargo.toml.in" > "$HERE/crates/pcie4-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/xdma-carc/Cargo.toml.in" > "$HERE/crates/xdma-carc/Cargo.toml"
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/xdma-cargo}
cd "$HERE/crates/xdma-carc"
exec taskset -c "$CPUS" cargo test -j${JOBS:-2} --release "$@"
