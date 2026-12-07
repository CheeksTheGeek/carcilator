#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/hdmi (workspace member): cargo test + clippy -D warnings; crates/hdmi-carc (out of workspace): generate its Cargo.toml, clippy.
# Usage: tools/hdmi/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS (default 2), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/hdmi} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/hdmi/tmp}
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/hdmi-carc/Cargo.toml.in" > "$HERE/crates/hdmi-carc/Cargo.toml"
cd "$HERE"
taskset -c "$CPUS" cargo test --release -j4 -p hdmi "$@"
taskset -c "$CPUS" cargo clippy -j4 -p hdmi --all-targets -- -D warnings
cd "$HERE/crates/hdmi-carc"
taskset -c "$CPUS" cargo clippy -j4 --all-targets -- -D warnings
