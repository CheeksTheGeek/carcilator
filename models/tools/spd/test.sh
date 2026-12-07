#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/spd (workspace member): cargo test + clippy -D warnings (also with the `mutation` feature); crates/spd-carc (out of workspace):
# generate its Cargo.toml (and periph-carc's, which it depends on), clippy.
# Usage: tools/spd/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS, JOBS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/spd} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/spd}
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/spd-carc/Cargo.toml.in" > "$HERE/crates/spd-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/periph-carc/Cargo.toml.in" > "$HERE/crates/periph-carc/Cargo.toml"
python3 -I "$HERE/tools/spd/gen_fields.py" --check
cd "$HERE/crates/spd"
taskset -c "$CPUS" cargo test -j"${JOBS:-2}" --release "$@"
taskset -c "$CPUS" cargo clippy -j"${JOBS:-2}" --release --all-targets -- -D warnings
taskset -c "$CPUS" cargo clippy -j"${JOBS:-2}" --release --all-targets --features mutation -- -D warnings
cd "$HERE/crates/spd-carc"
taskset -c "$CPUS" cargo clippy -j"${JOBS:-2}" --release --all-targets -- -D warnings
