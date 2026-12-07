#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/usb4 (workspace member): cargo test + clippy -D warnings; crates/usb4-carc (out of workspace): generate its Cargo.toml, clippy; the shell generator test.
# Usage: tools/usb4/test.sh [cargo test args...]
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS (default 1-15,17-31), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/usb4tr} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usb4tr} CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usb4-carc/Cargo.toml.in" > "$HERE/crates/usb4-carc/Cargo.toml"
cd "$HERE"
python3 -I tools/usb4/gen_shell.py --out "$TMPDIR/usb4_shell_check.sv"
grep -q 'carc_foreign = "usb4_carc::Usb4Env"' "$TMPDIR/usb4_shell_check.sv"
python3 -I tools/usb4/cts_check.py
prlimit --as=17179869184 -- timeout 3000 taskset -c "$CPUS" cargo test -j4 --release -p usb4 "$@"
taskset -c "$CPUS" cargo clippy -j4 --release -p usb4 --all-targets -- -D warnings
cd "$HERE/crates/usb4-carc"
taskset -c "$CPUS" cargo clippy -j4 --release --all-targets -- -D warnings
