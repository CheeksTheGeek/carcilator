#!/bin/bash
# usage: allnative.sh <outdir>: runs every probe + diag dir in native mode (and interp with INTERP=1), results in <outdir>/<chapter>.{n,i}.txt
cd "$(dirname "$0")"; . ./env.sh; out=$1; mode=${2:-native}; mkdir -p $out
for c in ${CHAPTERS:-c20 c21 c22 c23 c24 c25 c26 c27 c28 c29 c30 c31 c32 c33 c34 c35 c36 c40}; do
  : > $out/$c.$mode.txt
  for f in $c/*.sv; do taskset -c 28-31 ./judge.sh $mode $f >> $out/$c.$mode.txt 2>&1; done
  [ -d $c/diag ] && taskset -c 28-31 ./diag.sh $mode $c/diag | sed "s|^|$mode diag $c |" >> $out/$c.$mode.txt
  echo done >> $out/$c.$mode.txt
done
