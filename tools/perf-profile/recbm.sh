#!/bin/bash
# rec.sh <Design> <test> <iters> <tag> <exe> [carc]  -> perf.data in prof/rec/<tag>.data
D=$1; T=$2; IT=$3; TAG=$4; EXE=$5
P=/mnt/bulk/carc-scratch-ia/prof; mkdir -p $P/rec
SRC=/mnt/bulk/carc-bench/rtlmeter/work/$D/default/execute-0/$T
RD=/mnt/bulk/carc-tmp/v8-prof/rec-$TAG; rm -rf $RD; mkdir -p $RD
for e in $(ls $SRC); do case $e in _*) ;; *) ln -s $(readlink -f $SRC/$e) $RD/$e;; esac; done
cd $RD
PL=$(tail -1 $SRC/_execute/cmd | tr ' ' '\n' | grep '^+' | grep -v 'verilator+quiet' | grep -v iterations | tr '\n' ' ')
perf record -e branch-misses -c 20011 --call-graph fp -o $P/rec/$TAG.bm.data taskset -c ${CPU:-15} $EXE +verilator+quiet +iterations=$IT $PL > $P/rec/$TAG.out 2>&1
