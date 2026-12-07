#!/bin/bash
# usage: run3.sh <repro-name> [extra .v files...]
#   <repro-name> is a file in this directory without .sv (e.g. f2_hier_strength_driver). Builds it with Carcilator (native),
#   Verilator 5.032 and iverilog and prints what each does. Top module must be `tb`. Outputs go to $OUT (scratch).
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${OUT:-/mnt/bulk/carc-scratch-models/litedram/repro-out}
n=$1; shift
EX="$*"
export TMPDIR=/mnt/ssd/carc-ia/x1/tmp CARCILATOR_CODEGEN=native CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/litedram-3}
mkdir -p "$OUT" "$TMPDIR"; cd "$OUT" || exit 1
echo "=== $n carcilator"
rm -rf c_$n; mkdir c_$n
( cd c_$n && taskset -c "${CORES:-1-2}" timeout 900 /mnt/bulk/carc-target/models-bin-e97c/release/carcilator --binary --build \
    --no-self-profile -Mdir obj --top-module tb -Wno-fatal "$HERE/$n.sv" $EX > build.log 2>&1
  echo "build rc=$?"; grep -E "^%Error" build.log | head -5
  [ -x obj/Vtb ] && timeout 120 obj/Vtb | grep -v "^-" | head -8 )
echo "=== $n verilator"
rm -rf v_$n
taskset -c "${CORES:-1-2}" timeout 300 /usr/bin/verilator --binary --timing -Wno-fatal -Wno-lint -Wno-style --top-module tb -Mdir v_$n "$HERE/$n.sv" $EX > v_$n.log 2>&1
echo "build rc=$?"; grep -E "^%Error" v_$n.log | head -5
[ -x v_$n/Vtb ] && timeout 60 v_$n/Vtb | grep -v "^-" | head -8
echo "=== $n iverilog"
iverilog -g2012 -o iv_$n.vvp "$HERE/$n.sv" $EX 2>&1 | grep -v "typ expr" | head -5
timeout 120 vvp iv_$n.vvp | head -8
