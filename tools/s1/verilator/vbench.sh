#!/bin/bash
# usage: vbench.sh <name> <top> <clk> <rst|-> <cycles> ; env VARGS (extra verilator args; includes -f lists)
# Measures verilate, C++ build at -Os and -O2 (clean), prints a TSV-ish report. Run from the design's source dir.
set -u
export LC_ALL=C TMPDIR=/dev/shm/carc-tmp-s1
name=$1 top=$2 clk=$3 rst=$4 cyc=$5
V=/mnt/bulk/carc-ref/install/bin/verilator
OUT=/dev/shm/carc-tmp-s1/vb_$name
RES=/mnt/bulk/carc-bench/results/vb_$name.txt
T="/usr/bin/time -f %e\t%U\t%S\t%M"
: > $RES
echo "load_at_start $(cut -d' ' -f1-3 /proc/loadavg)" >> $RES
rm -rf $OUT; mkdir -p $OUT
CF="-DVTOP=V${top} -DVTOP_H=V${top}.h -DROOT_H=V${top}___024root.h -DROOT_T=V${top}___024root -DCLKP=$clk"
[ "$rst" != "-" ] && CF="$CF -DRSTP=$rst -DRST_ACTIVE=0"
echo "== verilate (wall user sys maxrssKB)" >> $RES
$T -o $RES -a $V --cc --exe -Wno-fatal -Wno-lint -Wno-style -Wno-WIDTH --no-timing --top-module $top -Mdir $OUT $VARGS -CFLAGS "$CF" /mnt/bulk/carc-bench/tb/tb.cpp > $OUT.vlog 2>&1
cd $OUT
echo "cpp_lines $(cat *.cpp *.h | wc -l)" >> $RES
echo "cpp_files $(ls *.cpp | wc -l)  bytes $(cat *.cpp *.h | wc -c)" >> $RES
echo "functions $(grep -hcE '^[A-Za-z_][A-Za-z0-9_:<>, ]*[ *&]V[A-Za-z0-9_]+(__[A-Za-z0-9_]+)*::[A-Za-z0-9_]+\(.*\) *(const)? *\{?$' *.cpp | paste -sd+ | bc)" >> $RES
echo "load_pre_build $(cut -d' ' -f1-3 /proc/loadavg)" >> $RES
for opt in -Os -O2; do
  rm -f *.o *.a *.gch V$top
  echo "== build OPT_FAST=$opt clean -j16 (wall user sys maxrss)" >> $RES
  $T -o $RES -a make -f V${top}.mk -j16 OBJCACHE= OPT_FAST=$opt V${top} > $OUT.build$opt 2>&1
  echo "load_after $(cut -d' ' -f1-3 /proc/loadavg)" >> $RES
  echo "binary_bytes $(stat -c %s V$top)  text $(size V$top | tail -1 | awk '{print $1}')" >> $RES
  echo "== build single-thread -j1 not run" >> /dev/null
  echo "== run $cyc cycles (wall user sys)" >> $RES
  $T -o $RES -a ./V$top $cyc >> $RES 2>&1
done
echo done >> $RES
