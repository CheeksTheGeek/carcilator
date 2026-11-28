#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build a pcie4_uscale_plus shell testbench with Carcilator: generate the shell (gen_shell.py) and the top-level testbench
# (gen_tb.py) from an IP configuration, then compile them with the application RTL and crates/pcie4-carc as the foreign module.
# Usage: tools/pcie4/build.sh <config.json|.xci> <pio|ref_ep> <out dir> [extra carcilator args...]
# Run:   <out dir>/obj/Vtb +PCIE4_HOST=<program> +PCIE4_CHECK     (under `timeout`; the testbench also has a time limit)
# Env: PCIE4_TARGET_ROOT (parent of the per-testbench Carcilator target dirs), CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the
#      runtime the generated model links, and pcie4-carc must name the same one), CPUS, CARCILATOR_TARGET_DIR, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CFG=$1; APP=$2; OUT=$3; shift 3
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie4-carc/Cargo.toml.in" > "$HERE/crates/pcie4-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/pcie4/gen_shell.py" "$CFG" "$OUT/shell.sv"
python3 -I "$HERE/tools/pcie4/gen_tb.py" "$CFG" "$APP" "$OUT/tb.sv" ${TB_ARGS:-}  # (TB_ARGS: e.g. --x-cc-tvalid-ns 20000)
case "$APP" in
  pio) APP_SV="$HERE/rtl/pcie4_pio/pcie4_pio.sv $HERE/rtl/pcie4_ref_ep/ep_strad.sv"; set -- -Wno-MULTIDRIVEN "$@" ;;   # (ep_strad.sv: the shared straddle helpers; initial-zeroed arrays)
  ref_ep) APP_SV="$HERE/rtl/pcie4_ref_ep/pcie4_ref_ep.sv $HERE/rtl/pcie4_ref_ep/ep_strad.sv"; set -- -Wno-MULTIDRIVEN "$@" ;;  # (initial-zeroed RAMs, as its run_tb.sh)
  *) echo "unknown app $APP"; exit 1 ;;
esac
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
# one target dir per testbench: a dir shared by different designs handed back another design's binary (2026-11-26: four
# of eight run_all builds ran the dma_e2e 256-bit model)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${PCIE4_TARGET_ROOT:-/mnt/bulk/carc-target/pcie4core-carc}/$(basename "$OUT")}
export TMPDIR=${TMPDIR:-/mnt/ssd/carc-ia/x1/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build -Mdir obj --top-module tb "$@" \
  "$OUT/shell.sv" $APP_SV "$OUT/tb.sv" \
  --rust-dep pcie4-carc="$HERE/crates/pcie4-carc"
