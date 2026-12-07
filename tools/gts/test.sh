#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Unit-level tests of the GTS shell (no simulator): the generator's port / tie-off re-check with its mutations, the port-table document freshness, crates/gts-axis (codecs, checker, rule
# catalogue gate with its negatives, limit pairs, spec_rev sweep), the version history of the GT rules (crates/pcie-rev), crates/gts-carc (build, clippy -D warnings).
# Usage: tools/gts/test.sh        Env: CPUS (default 3), CARGO_TARGET_DIR, CARC_SRC, GTS_TMPDIR
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
T=${GTS_TMPDIR:-/mnt/bulk/carc-scratch-models/ftile/test}
mkdir -p "$T"
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/ftile}
python3 -I "$HERE/tools/gts/ports.py" --check
python3 -I "$HERE/tools/gts/test_check_ports.py" "$T/gts_check_ports"
cd "$HERE"
taskset -c "$CPUS" cargo test -j1 --release -p gts-axis -p pcie-rev -- --nocapture
taskset -c "$CPUS" cargo clippy -j1 --release -p gts-axis --all-targets -- -D warnings
for c in pcie4-carc ptile-carc gts-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
cd "$HERE/crates/gts-carc"
taskset -c "$CPUS" cargo test -j1 --release
taskset -c "$CPUS" cargo clippy -j1 --release --all-targets -- -D warnings
