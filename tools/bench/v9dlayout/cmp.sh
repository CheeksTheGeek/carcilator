#!/bin/bash
# cmp.sh <EL2|E902> <N> name=exe ... : interleaved perf stat (cycles, instr, brmiss, L1d fills from L2, L1d load misses) on CPU 1, Verilator included
L=/mnt/ssd/carc-lanes/v9-dlayout; D=$1; N=$2; shift 2
if [ $D = EL2 ]; then RD=$L/rd/el2; PA="+verilator+quiet +iterations=${IT:-1000}"; VER=/mnt/bulk/carc-bench/rtlmeter/work/VeeR-EL2/default/compile-0/obj_dir/Vsim
elif [ $D = EH2 ]; then RD=$L/rd/eh2; PA="+verilator+quiet +iterations=${IT:-300}"; VER=/mnt/bulk/carc-bench/rtlmeter/work/VeeR-EH2/asic/compile-0/obj_dir/Vsim
else RD=$L/rd/e9; PA="+verilator+quiet +iterations=${IT:-2}"; VER=/mnt/bulk/carc-bench/rtlmeter/work/XuanTie-E902/default/compile-0/obj_dir/Vsim; fi
EV="cycles:u,instructions:u,branch-misses:u,ls_any_fills_from_sys.local_l2:u,L1-dcache-load-misses:u" EVV=1 \
 python3 -I /root/carcilator/.claude/worktrees/v9-dlayout/tools/bench/v9cyc/cyc.py 1 $N $RD "$PA" "$@" ver=$VER
