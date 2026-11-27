#!/bin/bash
# usage: run4.sh <name> <extra files...>  : like run.sh but with extra source files (unisims); carcilator + iverilog only
cd /mnt/bulk/carc-scratch-models/litedram/repro || exit 1
n=$1; shift
export TMPDIR=/mnt/ssd/carc-ia/x1/tmp CARCILATOR_CODEGEN=native CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/litedram-1
echo "=== $n carcilator"
rm -rf c_$n; mkdir -p c_$n; cd c_$n
EX=""; for f in "$@"; do EX="$EX $f"; done
taskset -c 5-6 timeout 600 /mnt/bulk/carc-target/models-bin-e97c/release/carcilator --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal ../$n.sv $EX > build.log 2>&1
echo "build rc=$?"; grep -E "^%Error" build.log | head -8
[ -x obj/Vtb ] && timeout 60 obj/Vtb | head -5
cd ..
echo "=== $n iverilog"
iverilog -g2012 -o iv_$n.vvp $n.sv $EX 2>&1 | grep -v "typ expr" | head -5 && timeout 60 vvp iv_$n.vvp | head -5
