#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the RISC-V debug end-to-end testbench with Carcilator: generate the foreign-module declarations (gen_shell.py), compile them with
# the reference RTL (rtl/riscv_dbg_ref) and crates/riscv-debug-carc as the foreign-module crate.
# Usage: tools/riscv-debug/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 1-2 timeout N <out dir>/obj/Vtb [+RV_SCRIPT=full] [+FAULT=n] [+DTM_FAULT=n]
# Env: RVDBG_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target), CARC (carcilator binary),
#      CARC_SRC (Carcilator source tree the binary was built from: its crates/carcilator-rt is the runtime the generated model links, and
#      the riscv-debug-carc / periph-carc crates must name the same one), CPUS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
for c in periph-carc riscv-debug-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/riscv-debug/gen_shell.py" --out "$OUT/shell.sv"
RTL="$HERE/rtl/riscv_dbg_ref"
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native CARGO_BUILD_JOBS=2
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${RVDBG_TARGET_ROOT:-/mnt/bulk/carc-target}/rvdbg-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/rvdbg/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$RTL/rv_hart_stub.sv" "$RTL/rv_dm.sv" "$RTL/rv_dtm.sv" "$RTL/tb_rvdbg.sv" \
  --rust-dep periph-carc="$HERE/crates/periph-carc" --rust-dep riscv-debug-carc="$HERE/crates/riscv-debug-carc"
