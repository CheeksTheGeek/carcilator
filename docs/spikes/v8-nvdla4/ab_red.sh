#!/bin/bash
# usage: ab_red.sh   -> builds red/{tree,mac16} off/on with carc.final, perf stat min of 3
. /mnt/ssd/carc-lanes/v8-nvdla4/env.sh
export LC_ALL=C CARCILATOR_CODEGEN=native-only
CARC=$L/carc.final
S=/mnt/bulk/carc-bench/rtlmeter/designs/NVDLA/src/NV_DW02_tree.v
build() { # dir tag off|on sources... -- defines
  d=$1; tag=$2; mode=$3; shift 3
  cd $L/red/$d; rm -rf nat_$tag
  if [ $mode = off ]; then export CARC_NO_BITFOLD_VAR=1 CARC_NO_TRACEUNROLL=1; else unset CARC_NO_BITFOLD_VAR CARC_NO_TRACEUNROLL; fi
  CARCILATOR_TARGET_DIR=$L/rtpool-ab-$d $SR taskset -c 22-31 $CARC --binary --Mdir nat_$tag --main --timing -Wno-fatal --top-module tb "$@" > nat_$tag.log 2>&1
}
build tree t_e1_off off -DNCYC=20000 -DNT=64 -DEVERY=1 $S tb.sv
build tree t_e1_on on -DNCYC=20000 -DNT=64 -DEVERY=1 $S tb.sv
build tree t_e4_off off -DNCYC=20000 -DNT=64 -DEVERY=4 $S tb.sv
build tree t_e4_on on -DNCYC=20000 -DNT=64 -DEVERY=4 $S tb.sv
A=$(cat $L/red/mac16/args.txt)
build mac16 m_e1_off off -DNCYC=2000 -DNI=2 -DEVERY=1 $A
build mac16 m_e1_on on -DNCYC=2000 -DNI=2 -DEVERY=1 $A
build mac16 m_e2_off off -DNCYC=2000 -DNI=2 -DEVERY=2 $A
build mac16 m_e2_on on -DNCYC=2000 -DNI=2 -DEVERY=2 $A
for t in tree/t_e1 tree/t_e4 mac16/m_e1 mac16/m_e2; do
  for m in off on; do
    best=""
    for r in 1 2 3; do
      o=$(cd $L/red/${t%/*}/nat_${t#*/}_$m && perf stat -x, -e instructions:u,cycles:u taskset -c 22 ./Vtb 2>&1)
      ins=$(echo "$o" | awk -F, '$3=="instructions:u"{print $1}'); cyc=$(echo "$o" | awk -F, '$3=="cycles:u"{print $1}'); acc=$(echo "$o" | grep -o "acc=[0-9a-f]*")
      echo "$t $m run$r ins=$ins cyc=$cyc $acc"
    done
  done
done > $L/ab_red.out 2>&1
echo done > $L/ab_red.done
