#!/bin/bash
# usage: lintall.sh <outdir>: front-end-only (--lint-only) verdicts of every diag design, results in <outdir>/<chapter>.lint.txt
cd "$(dirname "$0")"; . ./env.sh; out=$1; mkdir -p $out
for c in c20 c21 c22 c23 c24 c25 c26 c27 c28 c29 c30 c31 c32 c33 c34 c35 c36 c40; do
  [ -d $c/diag ] && taskset -c 28-31 ./diag.sh lint $c/diag | sed "s|^|lint diag $c |" > $out/$c.lint.txt
done
