#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/xspi (workspace member): cargo test + clippy -D warnings; crates/xspi-carc (out of workspace): generate its Cargo.toml, clippy.
# Usage: tools/xspi/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS, JOBS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-7,17-23}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/flash-xspi} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/flash-xspi/tmp}
mkdir -p "$TMPDIR"
python3 -I "$HERE/tools/xspi/gen_tables.py" --check
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/xspi-carc/Cargo.toml.in" > "$HERE/crates/xspi-carc/Cargo.toml"
cd "$HERE/crates/xspi"
taskset -c "$CPUS" cargo test -j"${JOBS:-4}" --release "$@"
taskset -c "$CPUS" cargo clippy -j"${JOBS:-4}" --release --all-targets -- -D warnings
cd "$HERE/crates/xspi-carc"
CARGO_TARGET_DIR=${CARGO_TARGET_DIR}-carc taskset -c "$CPUS" cargo clippy -j"${JOBS:-4}" --release --all-targets -- -D warnings
