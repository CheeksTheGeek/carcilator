#!/bin/bash
# Incremental-rebuild baseline after a one-line RTL change.  Run AFTER vbench.sh for the same <name> (its -O2 objects are reused).
# usage: vincr.sh <name> <top> <clk> <rst|-> <srcdir> <file-in-srcdir> <sed-expr>   ; env VARGS as for vbench.sh
# The edit is reverted at the end (the original file is restored from a copy, never via git).
set -u
export LC_ALL=C TMPDIR=/dev/shm/carc-tmp-s1
name=$1 top=$2 clk=$3 rst=$4 src=$5 file=$6 expr=$7
V=/mnt/bulk/carc-ref/install/bin/verilator
OUT=/dev/shm/carc-tmp-s1/vb_$name
RES=/mnt/bulk/carc-bench/results/vi_$name.txt
T="/usr/bin/time -f %e\t%U\t%S\t%M"
CF="-DVTOP=V${top} -DVTOP_H=V${top}.h -DROOT_H=V${top}___024root.h -DROOT_T=V${top}___024root -DCLKP=$clk"
[ "$rst" != "-" ] && CF="$CF -DRSTP=$rst -DRST_ACTIVE=0"
cd "$src" || exit 1
cp "$file" "$OUT.orig_edit_file"
: > $RES
echo "load_at_start $(cut -d' ' -f1-3 /proc/loadavg)" >> $RES
sed -i "$expr" "$file"
echo "diff_lines $(diff "$OUT.orig_edit_file" "$file" | grep -c '^[<>]')" >> $RES
touch $OUT/.stamp; sleep 1
echo "== re-verilate after edit (wall user sys maxrssKB)" >> $RES
$T -o $RES -a $V --cc --exe -Wno-fatal -Wno-lint -Wno-style -Wno-WIDTH --no-timing --top-module $top -Mdir $OUT $VARGS -CFLAGS "$CF" /mnt/bulk/carc-bench/tb/tb.cpp > $OUT.vlog2 2>&1
echo "changed_cpp $(find $OUT -name '*.cpp' -newer $OUT/.stamp | wc -l) of $(ls $OUT/*.cpp | wc -l)  changed_h $(find $OUT -name '*.h' -newer $OUT/.stamp | wc -l)" >> $RES
echo "changed_cpp_bytes $(find $OUT -name '*.cpp' -newer $OUT/.stamp -printf '%s\n' | paste -sd+ | bc)" >> $RES
cd $OUT
echo "load_pre_build $(cut -d' ' -f1-3 /proc/loadavg)" >> $RES
echo "== make -j16 OPT_FAST=-O2 incremental (wall user sys maxrss)" >> $RES
$T -o $RES -a make -f V${top}.mk -j16 OBJCACHE= OPT_FAST=-O2 V${top} > $OUT.build-incr 2>&1
echo "recompiled_objs $(find $OUT -name '*.o' -newer $OUT/.stamp | wc -l) of $(ls $OUT/*.o | wc -l)" >> $RES
echo "load_after $(cut -d' ' -f1-3 /proc/loadavg)" >> $RES
cp "$OUT.orig_edit_file" "$src/$file"
echo done >> $RES
