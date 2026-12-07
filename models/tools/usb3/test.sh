#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/usb3 and crates/usb3-pipe (workspace members): cargo test + clippy -D warnings; crates/usb3-pipe-carc (out of workspace): generate its Cargo.toml, clippy.
# Usage: tools/usb3/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS (default 2), JOBS (cargo -j, default 1), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-2}
JOBS=${JOBS:-1}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/usb3} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usb3/tmp}
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usb3-pipe-carc/Cargo.toml.in" > "$HERE/crates/usb3-pipe-carc/Cargo.toml"
cd "$HERE"
taskset -c "$CPUS" cargo test -j"$JOBS" -p usb3 -p usb3-pipe "$@"
taskset -c "$CPUS" cargo clippy -j"$JOBS" -p usb3 -p usb3-pipe --all-targets -- -D warnings
cd "$HERE/crates/usb3-pipe-carc"
taskset -c "$CPUS" cargo clippy -j"$JOBS" --all-targets -- -D warnings
