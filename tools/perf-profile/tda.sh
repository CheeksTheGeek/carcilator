#!/bin/bash
# tda.sh <Design> <test> <iters> <tag> <exe> <metricgroup> : perf stat -M <group>
D=$1; T=$2; IT=$3; TAG=$4; EXE=$5; MG=$6
P=/mnt/bulk/carc-scratch-ia/prof
SRC=/mnt/bulk/carc-bench/rtlmeter/work/$D/default/execute-0/$T
RD=/mnt/bulk/carc-tmp/v8-prof/tda-$TAG; rm -rf $RD; mkdir -p $RD
for e in $(ls $SRC); do case $e in _*) ;; *) ln -s $(readlink -f $SRC/$e) $RD/$e;; esac; done
cd $RD
PL=$(tail -1 $SRC/_execute/cmd | tr ' ' '\n' | grep '^+' | grep -v 'verilator+quiet' | grep -v iterations | tr '\n' ' ')
perf stat -M $MG -o $P/runs/$TAG.tda taskset -c ${CPU:-15} $EXE +verilator+quiet +iterations=$IT $PL > /dev/null 2>&1
