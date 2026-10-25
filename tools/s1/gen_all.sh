#!/bin/sh
# Generate every S1 variant under $B.  Op/signal counts from Verilator 5.053 stats (see docs/spikes/s1-build-time.md).
B=${B:-/mnt/bulk/carc-target/s1}
G=$(dirname "$0")/gen.py
gen() { _nm=$1; shift; python3 "$G" --out "$B/$_nm" "$@" | sed "s|^|$_nm |"; }
IBEX="--ops 8300 --cold-ops 3200 --sigs-per-op 0.046 --groups 4 --leaf-ops 300"
VEER="--ops 56800 --cold-ops 32700 --sigs-per-op 0.081 --groups 16 --leaf-ops 400"
OT="--ops 669000 --cold-ops 467000 --sigs-per-op 0.078 --groups 64 --leaf-ops 600"
for pair in "ibex:$IBEX" "veer:$VEER" "ot:$OT"; do
  d=${pair%%:*}; A=${pair#*:}
  [ -n "$ONLY" ] && [ "$ONLY" != "$d" ] && continue
  gen $d-F $A --layout flat
  gen $d-U $A --layout hier-1crate
  gen $d-UC $A --layout hier-crates
  gen $d-R8 $A --layout hier-1crate --repl 8
  gen $d-R8C $A --layout hier-crates --repl 8
done
# bytes-matched (ibex x3, veer x3 [veer5 = x5 is a 1.9x over-dense upper bound], ot x3)
# bytes-matched ("dense") scales: ops multiplied so generated machine code ~ Verilator's model text size
if [ -z "$ONLY" ] || [ "$ONLY" = dense ]; then
  D3="--sigs-per-op 0.046 --groups 4 --leaf-ops 300"
  for v in U:hier-1crate UC:hier-crates F:flat R8C:hier-crates; do
    n=${v%%:*}; l=${v#*:}; r=""; [ "$n" = R8C ] && r="--repl 8"
    gen ibex3-$n --ops 24900 --cold-ops 9600 --sigs-per-op 0.046 --groups 4 --leaf-ops 300 --layout $l $r
    gen veer3-$n --ops 170400 --cold-ops 98100 --sigs-per-op 0.081 --groups 16 --leaf-ops 400 --layout $l $r
    gen veer5-$n --ops 284000 --cold-ops 163500 --sigs-per-op 0.081 --groups 16 --leaf-ops 400 --layout $l $r
    gen ot3-$n --ops 2007000 --cold-ops 1401000 --sigs-per-op 0.078 --groups 64 --leaf-ops 600 --layout $l $r
  done
fi
# function-size sweep (ONLY=sweep): 9 large definitions, K = ops per generated function
if [ "$ONLY" = sweep ]; then
  for k in 200 1000 5000 20000; do
    gen veer-K${k}U --ops 56800 --cold-ops 32700 --sigs-per-op 0.081 --groups 4 --leaf-ops 14000 --sub-ops 500 --chunk $k --layout hier-1crate
    gen veer-K${k}UC --ops 56800 --cold-ops 32700 --sigs-per-op 0.081 --groups 4 --leaf-ops 14000 --sub-ops 500 --chunk $k --layout hier-crates
  done
fi
