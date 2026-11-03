#!/bin/bash
# run.sh <cfg e.g. XuanTie-E902> <exe> <test> <iterations> <outdir> [env...]
# Runs a built simulator on an RTLMeter test (+iterations=N), stdout compared with Verilator's.
CFG=$1; EXE=$2; T=$3; IT=$4; CD=$5
W=/mnt/bulk/carc-bench/rtlmeter/work
SRC=$W/$CFG/default/execute-0/$T
rm -rf $CD; mkdir -p $CD/_execute
for e in $(ls $SRC); do case $e in _*) ;; *) ln -s $(readlink -f $SRC/$e) $CD/$e;; esac; done
PLUS=$(tail -1 $SRC/_execute/cmd | tr ' ' '\n' | grep '^+' | grep -v 'verilator+quiet' | tr '\n' ' ')
PLUS=$(echo "$PLUS" | sed -E "s/\+iterations=[0-9]+/+iterations=$IT/")
cd $CD
/usr/bin/time -f "wall %e s user %U s maxrss %M KB" -o time.txt timeout ${TMO:-1800} taskset -c ${CPUS:-16-31} $EXE $PLUS > out.txt 2> err.txt
echo "rc $?" >> time.txt
cat time.txt
