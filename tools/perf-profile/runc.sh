#!/bin/bash
# runv.sh <Design> <test> <iters> <tag> [perf stat events|-]   -> prof/runs/<tag>.{out,time,stat}
D=$1; T=$2; IT=$3; TAG=$4; EV=${5:-cycles,instructions,branches,branch-misses,L1-dcache-loads,L1-dcache-load-misses}; EXE=$6
P=/mnt/bulk/carc-scratch-ia/prof; mkdir -p $P/runs
SRC=/mnt/bulk/carc-bench/rtlmeter/work/$D/default/execute-0/$T
RD=/mnt/bulk/carc-tmp/v8-prof/run-$TAG; rm -rf $RD; mkdir -p $RD
for e in $(ls $SRC); do case $e in _*) ;; *) ln -s $(readlink -f $SRC/$e) $RD/$e;; esac; done
cd $RD
PL=$(tail -1 $SRC/_execute/cmd | tr ' ' '\n' | grep '^+' | grep -v 'verilator+quiet' | grep -v iterations | tr '\n' ' ')
CARC_RT_STATS=1 perf stat -x, -o $P/runs/$TAG.stat -e $EV taskset -c ${CPU:-15} /usr/bin/time -f "wall %e s user %U sys %S maxrss %M KB" -o $P/runs/$TAG.time $EXE +verilator+quiet +iterations=$IT $PL > $P/runs/$TAG.out 2>&1
