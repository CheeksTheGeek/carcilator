#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/usbpd (workspace member): cargo test + clippy -D warnings; crates/usbpd-carc (out of workspace): generate its Cargo.toml, clippy.
# Usage: tools/usbpd/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS (default 1-15,17-31), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/usbpd} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usbpd} CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usbpd-carc/Cargo.toml.in" > "$HERE/crates/usbpd-carc/Cargo.toml"
cd "$HERE"
taskset -c "$CPUS" cargo test --release -j4 -p usbpd "$@"
taskset -c "$CPUS" cargo clippy --release -j4 -p usbpd --all-targets -- -D warnings
taskset -c "$CPUS" cargo clippy --release -j4 -p usbpd --all-targets --features mutation -- -D warnings
cd "$HERE/crates/usbpd-carc"
taskset -c "$CPUS" cargo clippy --release -j4 --all-targets -- -D warnings
