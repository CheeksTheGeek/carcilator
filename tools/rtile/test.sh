#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Unit-level tests of the R-tile shell (no simulator): the generator's port / tie-off re-check with its mutations, the port-table document
# freshness, the generated reference application up to date, crates/rtile-axis (codecs, credit handshakes, checker, rule catalogue gate with
# its negatives), crates/rtile-carc (build, clippy -D warnings).
# Usage: tools/rtile/test.sh        Env: CPUS (default 3), CARGO_TARGET_DIR, CARC_SRC, RTILE_TMPDIR
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
T=${RTILE_TMPDIR:-/mnt/bulk/carc-scratch-models/rtl-test}
mkdir -p "$T"
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/rtl}
python3 -I "$HERE/tools/rtile/ports.py" --check
# Appendix D of both guides (TL / TLP Bypass forwarding table): the Rust table and the document are generated from the guide texts (skipped where the texts are not available)
python3 -I "$HERE/tools/bypass/gen_table.py" --check
python3 -I "$HERE/tools/rtile/test_check_ports.py" "$T/check_ports"
# rtl/rtile_ref/rtile_ref.sv is generated from rtl/ptile_ref/ptile_ref.sv: it must be current
cp "$HERE/rtl/rtile_ref/rtile_ref.sv" "$T/rtile_ref.sv.committed"
python3 -I "$HERE/tools/rtile/mk_rtile_ref.py" "$HERE" > /dev/null
cmp "$HERE/rtl/rtile_ref/rtile_ref.sv" "$T/rtile_ref.sv.committed" || { echo "rtl/rtile_ref/rtile_ref.sv was stale (regenerated: commit it)"; exit 1; }
cd "$HERE"
taskset -c "$CPUS" cargo test -j1 --release -p rtile-axis -- --nocapture
taskset -c "$CPUS" cargo clippy -j1 --release -p rtile-axis --all-targets -- -D warnings
for c in pcie4-carc ptile-carc rtile-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
cd "$HERE/crates/rtile-carc"
taskset -c "$CPUS" cargo test -j1 --release
taskset -c "$CPUS" cargo clippy -j1 --release --all-targets -- -D warnings
