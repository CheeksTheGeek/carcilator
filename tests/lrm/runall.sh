#!/bin/bash
# usage: runall.sh <mode> <outfile> probe.sv...   (probes relative to tests/lrm)
cd "$(dirname "$0")"; mode=$1; out=$2; shift 2
: > $out
for f in "$@"; do taskset -c 28-31 ./judge.sh $mode $f >> $out 2>&1; done
echo done >> $out
