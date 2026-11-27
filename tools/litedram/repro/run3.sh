#!/bin/bash
# usage: run.sh <name>   builds repro <name>.sv with carcilator, then verilator 5.032 and iverilog for comparison
cd /mnt/bulk/carc-scratch-models/litedram/repro || exit 1
n=$1
export TMPDIR=/mnt/ssd/carc-ia/x1/tmp CARCILATOR_CODEGEN=native CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/litedram-1
echo "=== $n carcilator"
rm -rf c_$n; mkdir -p c_$n; cd c_$n
taskset -c 5-6 timeout 600 /mnt/bulk/carc-target/models-bin-e97c/release/carcilator --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal ../$n.sv > build.log 2>&1
echo "build rc=$?"; grep -E "^%Error" build.log | head -5
ls obj | head -5
for b in obj/Vtb obj/Vsim obj/tb; do [ -x $b ] && { timeout 60 $b | head -5; break; }; done
cd ..
echo "=== $n verilator"
rm -rf v_$n; taskset -c 5-6 timeout 300 /usr/bin/verilator --binary --timing -Wno-fatal -Wno-lint -Wno-style --top-module tb -Mdir v_$n $n.sv > v_$n.log 2>&1
echo "build rc=$?"; grep -E "^%Error" v_$n.log | head -5
[ -x v_$n/Vtb ] && timeout 60 v_$n/Vtb | head -5
echo "=== $n iverilog"
iverilog -g2012 -o iv_$n.vvp $n.sv 2>&1 | head -5 && timeout 60 vvp iv_$n.vvp | head -5
