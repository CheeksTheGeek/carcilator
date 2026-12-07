#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Tests of crates/qdma-carc (no simulator): generate the Cargo.toml files, cargo test (engines at transaction level, then the shell
# through the real endpoint core with the Rust user model).
# Usage: tools/qdma/test.sh [cargo test args...]
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS (default 1), JOBS (default 1),
#      PCIE4_TEST_PATH (fast|composed).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1}
JOBS=${JOBS:-1}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie4-carc/Cargo.toml.in" > "$HERE/crates/pcie4-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/qdma-carc/Cargo.toml.in" > "$HERE/crates/qdma-carc/Cargo.toml"
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/qdma-cargo}
# the generated shells' port lists against the Vivado instantiation templates (docs/ref/qdma_ports.md), with mutations the check must catch
python3 -I "$HERE/tools/qdma/test_ports.py" "${QDMA_TMPDIR:-${TMPDIR:-/mnt/bulk/carc-scratch-models/qdma-test}}/ports"
cd "$HERE/crates/qdma-carc"
exec taskset -c "$CPUS" cargo test -j"$JOBS" --release "$@"
