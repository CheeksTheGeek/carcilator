#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build a F-tile shell testbench with Carcilator: generate the shell (gen_shell.py) and the testbench (gen_tb.py) from a config, then
# compile them with rtl/ftile_ref and crates/ftile-carc (on crates/pcie4-carc) as the foreign module.
# Usage: tools/ftile/build.sh <config.json> <out dir> [extra carcilator args...]     (TB_ARGS: extra gen_tb.py args)
# Run:   <out dir>/obj/Vtb +PCIE4_HOST=<program> +FTILE_CHECK      (under `timeout`; the testbench also has a time limit)
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (default 3), CARCILATOR_TARGET_DIR, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CFG=$1; OUT=$2; shift 2
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
for c in pcie4-carc ptile-carc ftile-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/ftile/gen_shell.py" "$CFG" "$OUT/shell.sv"
python3 -I "$HERE/tools/ftile/gen_tb.py" "$CFG" "$OUT/tb.sv" ${TB_ARGS:-}
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/ftile/carc-$(basename "$OUT")}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ftile/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-MULTIDRIVEN "$@" \
  "$OUT/shell.sv" "$HERE/rtl/ftile_ref/ftile_ref.sv" "$HERE/rtl/ftile_ref_sr/ftile_ref_sr.sv" "$HERE/rtl/ftile_rp_ref/ftile_rp_ref.sv" "$HERE/rtl/ftile_rp_ref_x16/ftile_rp_ref_x16.sv" "$HERE/rtl/ftile_up_ref/ftile_up_ref.sv" "$OUT/tb.sv" \
  --rust-dep ftile-carc="$HERE/crates/ftile-carc"
