#!/bin/bash
# vbuild.sh <Design> <top> <clockmacro> [extra verilator flags]  -> prof/vlt/<Design>/Vsim (O3, -g, frame ptrs, single thread)
D=$1; TOP=$2; CLK=$3; shift 3
W=/mnt/bulk/carc-bench/rtlmeter/work/$D/default/compile-0
O=/mnt/bulk/carc-scratch-ia/prof/vlt/$D; rm -rf $O; mkdir -p $O
export TMPDIR=/mnt/bulk/carc-tmp/v8-prof
cd $W
SC="systemd-run --scope -q --slice=carc-lanes.slice -p MemorySwapMax=0 -p MemoryMax=16G -p OOMPolicy=continue taskset -c 0-15"
/usr/bin/time -f "verilate+build wall %e s" $SC env LC_ALL=C /mnt/bulk/carc-ref/install/bin/verilator --binary -O3 --threads 1 --timing --quiet-stats -Wno-fatal --prefix Vsim --top-module $TOP +incdir+verilogIncludeFiles +define+__RTLMETER_MAIN_CLOCK=$CLK -f filelist --autoflush --Mdir $O \
  -CFLAGS "-g -fno-omit-frame-pointer" -MAKEFLAGS "OPT_FAST=-O3 OPT_SLOW=-O1" -j 8 "$@" > $O/build.log 2>&1
echo rc=$? >> $O/build.log
