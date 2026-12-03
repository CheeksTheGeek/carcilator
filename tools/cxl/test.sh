#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# crates/cxl (workspace member): cargo test + clippy -D warnings (also with the `mutation` feature), the generated tables checked against the specification texts
# (history.py, compliance.py, when the texts are present); crates/cxl-carc (out of workspace): generate its Cargo.toml, test + clippy.
# Usage: tools/cxl/test.sh
# Env: CARC_SRC (Carcilator source tree; its crates/carcilator-rt is linked), CARGO_TARGET_DIR, CPUS, JOBS, TMPDIR, CXL_SPECS (directory of the specification texts).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
SPEC=${CXL_SPECS:-/mnt/ssd/carc-models-specs/cxl}/CXL-Specification_rev4p0_ver1p0_2026February26_clean_evalcopy_v2.txt
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/cxl4} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/cxl4/tmp}
mkdir -p "$TMPDIR"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/cxl-carc/Cargo.toml.in" > "$HERE/crates/cxl-carc/Cargo.toml"
if [ -f "$SPEC" ]; then
  # the generated tables must be current: regenerate into a scratch copy of the docs and compare
  S=$(mktemp -d "$TMPDIR/cxl-gen.XXXXXX")
  cp "$HERE"/docs/ref/cxl/history.md "$HERE"/docs/ref/cxl/compliance.md "$HERE"/docs/ref/cxl/compliance.tsv "$S"/
  (cd "$HERE" && python3 -I tools/cxl/compliance.py --spec "$SPEC" --out-dir docs/ref/cxl --check)
  (cd "$HERE" && python3 -I tools/cxl/hist.py)
  git -C "$HERE" diff --quiet -- docs/ref/cxl/history.md docs/ref/cxl/compliance.md docs/ref/cxl/compliance.tsv || { echo "docs/ref/cxl is stale: commit the regenerated tables"; git -C "$HERE" diff --stat -- docs/ref/cxl; exit 1; }
  rm -rf "$S"
else
  echo "specification text not found ($SPEC): generated tables not re-checked"
fi
# the generated slot layouts (crates/cxl/src/slots_data.rs, rtl/cxl_ref/cxl_slots.svh) must match docs/ref/cxl/slot_formats.def
python3 -I "$HERE/tools/cxl/gen_slots.py" --check || { echo "slot layouts are stale: run tools/cxl/gen_slots.py"; exit 1; }
python3 -I "$HERE/tools/cxl/gen_nist_sv.py" --check || { echo "nist_gcm96.mem is stale: run tools/cxl/gen_nist_sv.py"; exit 1; }
cd "$HERE/crates/cxl"
taskset -c "$CPUS" cargo test -j"${JOBS:-2}" --release "$@"
taskset -c "$CPUS" cargo clippy -j"${JOBS:-2}" --release --all-targets -- -D warnings
taskset -c "$CPUS" cargo clippy -j"${JOBS:-2}" --release --all-targets --features mutation -- -D warnings
cd "$HERE/crates/cxl-carc"
taskset -c "$CPUS" cargo test -j"${JOBS:-2}" --release
taskset -c "$CPUS" cargo clippy -j"${JOBS:-2}" --release --all-targets -- -D warnings
