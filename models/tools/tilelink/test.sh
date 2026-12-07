#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/tilelink (workspace member): cargo test + clippy -D warnings; crates/tilelink-carc (out of workspace): generate its Cargo.toml, clippy.
# Usage: tools/tilelink/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS (default 3), JOBS (default 1), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
JOBS=${JOBS:-1}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/obus} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/obus/tmp}
mkdir -p "$TMPDIR"
for c in amba-carc tilelink-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
cd "$HERE/crates/tilelink"
taskset -c "$CPUS" cargo test -j"$JOBS" --release "$@"
taskset -c "$CPUS" cargo clippy -j"$JOBS" --release --all-targets -- -D warnings
cd "$HERE/crates/tilelink-carc"
taskset -c "$CPUS" cargo clippy -j"$JOBS" --release --all-targets -- -D warnings
