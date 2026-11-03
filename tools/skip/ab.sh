#!/bin/bash
# ab.sh <cfg> <test> <iters> <outdir> <exeA> <exeB>... : run each binary under perf stat, compare stdout and print instructions/cycles
CFG=$1; T=$2; IT=$3; OUT=$4; shift 4
W=/mnt/bulk/carc-bench/rtlmeter/work
SRC=$W/$CFG/default/execute-0/$T
i=0
for EXE in "$@"; do
  CD=$OUT/r$i; rm -rf $CD; mkdir -p $CD/_execute
  for e in $(ls $SRC); do case $e in _*) ;; *) ln -s $(readlink -f $SRC/$e) $CD/$e;; esac; done
  PLUS=$(tail -1 $SRC/_execute/cmd | tr ' ' '\n' | grep '^+' | grep -v 'verilator+quiet' | tr '\n' ' ')
  PLUS=$(echo "$PLUS" | sed -E "s/\+iterations=[0-9]+/+iterations=$IT/")
  ( cd $CD && RUST_MIN_STACK=2147483648 timeout ${TMO:-3000} taskset -c ${CPUS:-16-31} perf stat -x, -e instructions,cycles -o perf.txt $EXE $PLUS > out.txt 2> err.txt; echo "rc $?" >> perf.txt )
  echo "== $EXE"; grep -E "instructions|cycles|rc" $CD/perf.txt | cut -d, -f1,3,5 | tr '\n' ' '; echo
  i=$((i+1))
done
# the simulator's own "- Verilator: ..." report lines carry wall times: compare the rest
for j in $(seq 0 $((i-1))); do grep -v '^- ' $OUT/r$j/out.txt > $OUT/r$j/out.cmp; done
for j in $(seq 1 $((i-1))); do if cmp -s $OUT/r0/out.cmp $OUT/r$j/out.cmp; then echo "stdout (minus the '- ' report lines) r0 == r$j"; else echo "stdout r0 != r$j"; fi; done
