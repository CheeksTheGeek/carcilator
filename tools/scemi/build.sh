#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build a SCE-MI example testbench with Carcilator: the SV library (rtl/scemi/scemi_pipes.sv, scemi_macros.sv, scemi_func.sv), the
# example RTL, the DPI module of the example and crates/scemi-carc as the Rust dependency.
# Usage: tools/scemi/build.sh <pipe|macro|func> <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 1-2 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: SCEMI_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target), CARC (carcilator binary),
#      CPUS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
KIND=$1; NAME=$2; OUT=$3; shift 3
GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CPUS=${CPUS:-1-15,17-31}
RTL="$HERE/rtl/scemi"
case "$KIND" in
  pipe)  FILES="$RTL/scemi_pipes.sv $RTL/crc_engine.sv $RTL/pipe_xactors.sv"; TB="$RTL/tb_pipe.sv"; DPI="$RTL/pipe_dpi.rs" ;;
  macro) FILES="$RTL/scemi_macros.sv $RTL/macro_dut.sv"; TB="$RTL/tb_macro.sv"; DPI="$RTL/macro_dpi.rs" ;;
  func)  FILES="$RTL/scemi_func.sv $RTL/crc_engine.sv $RTL/func_xactor.sv"; TB="$RTL/tb_func.sv"; DPI="$RTL/func_dpi.rs" ;;
  *) echo "kind must be pipe|macro|func"; exit 1 ;;
esac
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${SCEMI_TARGET_ROOT:-/mnt/bulk/carc-target}/scemi-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/scemi/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  $FILES "$TB" "$DPI" --rust-dep scemi-carc="$HERE/crates/scemi-carc"
