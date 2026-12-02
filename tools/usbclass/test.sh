#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/usbclass (workspace member): cargo test + clippy -D warnings; crates/usbclass-carc (out of workspace): generate its Cargo.toml,
# clippy; the generated shell compiles with the catalogue of parameters of the foreign module.
# Usage: tools/usbclass/test.sh [cargo test args]
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usbclass-carc/Cargo.toml.in" > "$HERE/crates/usbclass-carc/Cargo.toml"
cd "$HERE"
"$HERE/tools/usbclass/cg.sh" test -j4 --release -p usbclass "$@"
"$HERE/tools/usbclass/cg.sh" clippy -j4 --release -p usbclass --all-targets -- -D warnings
cd "$HERE/crates/usbclass-carc"
"$HERE/tools/usbclass/cg.sh" clippy -j4 --release --all-targets -- -D warnings
