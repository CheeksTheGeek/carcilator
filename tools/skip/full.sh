#!/bin/bash
# full.sh <cfg> <test> <iters> <exe> <outdir>: run at the RTLMeter iteration count, compare stdout with Verilator's reference
CFG=$1; T=$2; IT=$3; EXE=$4; CD=$5
W=/mnt/bulk/carc-bench/rtlmeter/work
SRC=$W/$CFG/default/execute-0/$T
rm -rf $CD; mkdir -p $CD/_execute
for e in $(ls $SRC); do case $e in _*) ;; *) ln -s $(readlink -f $SRC/$e) $CD/$e;; esac; done
PLUS=$(tail -1 $SRC/_execute/cmd | tr ' ' '\n' | grep '^+' | grep -v 'verilator+quiet' | tr '\n' ' ')
[ -n "$IT" ] && PLUS=$(echo "$PLUS" | sed -E "s/\+iterations=[0-9]+/+iterations=$IT/")
cd $CD
RUST_MIN_STACK=2147483648 /usr/bin/time -f "wall %e s user %U s maxrss %M KB" -o time.txt timeout ${TMO:-6000} taskset -c ${CPUS:-16-31} perf stat -x, -e instructions,cycles -o perf.txt $EXE $PLUS > out.txt 2> err.txt
echo "rc $?" >> time.txt
grep -v '^- ' out.txt | sed 's/^ *[0-9.]* | //' > out.cmp
sed 's/^ *[0-9.]* | //' $SRC/_execute/stdout.log | grep -v '^- ' > ref.cmp
if cmp -s out.cmp ref.cmp; then echo "stdout IDENTICAL to Verilator ($CFG $T)"; else echo "stdout DIFFERS ($CFG $T)"; diff out.cmp ref.cmp | head -5; fi
cat time.txt; grep -E "instructions|cycles" perf.txt | cut -d, -f1,3
