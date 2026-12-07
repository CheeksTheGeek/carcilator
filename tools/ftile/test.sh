#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Unit-level tests of the F-tile shell (no simulator): the generator's port / tie-off re-check with its mutations, the port-table
# document freshness, crates/ftile-axis (codecs, credit model, checker, rule catalogue gate with its negatives), crates/ftile-carc
# (conversions), clippy -D warnings on both.
# Usage: tools/ftile/test.sh        Env: CPUS (default 3), CARGO_TARGET_DIR, CARC_SRC
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/ptl}
python3 -I "$HERE/tools/ftile/ports.py" --check
# Appendix D of both guides (TL / TLP Bypass forwarding table): the Rust table and the document are generated from the guide texts (skipped where the texts are not available)
python3 -I "$HERE/tools/bypass/gen_table.py" --check
python3 -I "$HERE/tools/ftile/test_check_ports.py" "${FTILE_TMPDIR:-/mnt/bulk/carc-scratch-models/ptl-test}/check_ports"
cd "$HERE"
taskset -c "$CPUS" cargo test -j1 --release -p ftile-axis -- --nocapture
taskset -c "$CPUS" cargo clippy -j1 --release -p ftile-axis --all-targets -- -D warnings
for c in pcie4-carc ftile-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
cd "$HERE/crates/ftile-carc"
taskset -c "$CPUS" cargo test -j1 --release
taskset -c "$CPUS" cargo clippy -j1 --release --all-targets -- -D warnings
