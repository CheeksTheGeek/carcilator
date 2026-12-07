#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Unit-level tests of the F-tile shell (no simulator): the generator's port / tie-off re-check with its mutations, the port-table document
# freshness, the generated reference applications up to date, crates/ftile-axis (codecs, checker, rule catalogue gate with its negatives, limit
# pairs, pins), crates/ftile-carc (build, clippy -D warnings), the version history of the FT rules (crates/pcie-rev).
# Usage: tools/ftile/test.sh        Env: CPUS (default 3), CARGO_TARGET_DIR, CARC_SRC, FTILE_TMPDIR
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
T=${FTILE_TMPDIR:-/mnt/bulk/carc-scratch-models/ftile/test}
mkdir -p "$T"
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/ftile}
python3 -I "$HERE/tools/ftile/ports.py" --check
# the rules document is the catalogue (crates/ftile-axis/tests/rules_gate.rs); the Appendix C table of the guide (TLP Bypass forwarding): see tools/ftile/gen_bypass.py
python3 -I "$HERE/tools/ftile/test_check_ports.py" "$T/check_ports"
python3 -I "$HERE/tools/ftile/mk_ftile_ref.py" "$HERE" --check
cd "$HERE"
taskset -c "$CPUS" cargo test -j1 --release -p ftile-axis -p pcie-rev -- --nocapture
taskset -c "$CPUS" cargo clippy -j1 --release -p ftile-axis --all-targets -- -D warnings
for c in pcie4-carc ptile-carc ftile-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
cd "$HERE/crates/ftile-carc"
taskset -c "$CPUS" cargo test -j1 --release
taskset -c "$CPUS" cargo clippy -j1 --release --all-targets -- -D warnings
