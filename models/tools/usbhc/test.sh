#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/usbhc (workspace member): cargo test + clippy -D warnings; crates/usbhc-carc (out of workspace): generate its Cargo.toml (and the
# crates it links), clippy.
# Usage: tools/usbhc/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/usbhc} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usbhc/tmp} CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p "$TMPDIR"
for c in pcie4-carc xdma-carc usb3-pipe-carc usbhc-carc; do
  sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"
done
cd "$HERE/crates/usbhc"
taskset -c "$CPUS" cargo test -j4 --release "$@"
taskset -c "$CPUS" cargo clippy -j4 --release --all-targets -- -D warnings
cd "$HERE/crates/usbhc-carc"
taskset -c "$CPUS" cargo clippy -j4 --release --all-targets -- -D warnings
