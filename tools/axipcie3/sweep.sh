#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Seed sweep of the axipcie3 end-to-end runs: the normal run of every configuration built by tools/axipcie3/run_all.sh is repeated with +A3_SEED=1..N
# (N default 20; the seed moves the release of sys_rst_n against axi_aclk by (seed * 937) mod 4001 ps, so the reset / clock rules are checked at 20 phases)
# on the binaries run_all.sh built. It fails when a seed's run does not PASS (host program, TL checker, Rust port monitor, no SV monitor violation), when a run
# was not executed, or when the seeds do not differ in the release time they print (a sweep of identical runs).
# Usage: tools/axipcie3/sweep.sh [N] [config ...]       Env: OUT_ROOT (the SAME dir run_all.sh built into), CPUS, PAR (default 6), RUN_TIMEOUT
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:?set OUT_ROOT to the scratch dir tools/axipcie3/run_all.sh built into}
CPUS=${CPUS:-1-15,17-31}
PAR=${PAR:-6}
RUN_TIMEOUT=${RUN_TIMEOUT:-1800}
N=${1:-20}
[ $# -gt 0 ] && shift
CFGS=${*:-64 128 256 512}
OUTD=$OUT_ROOT/sweep
mkdir -p "$OUTD"
one() {
  local c=$1 s=$2 d=$OUT_ROOT/$1
  [ -x "$d/obj/Vtb" ] || { echo "[$c seed $s] FAIL no binary $d/obj/Vtb"; return; }
  (cd "$d" && timeout "$RUN_TIMEOUT" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) -- ./obj/Vtb +PCIE4_HOST=xdma_bridge +PCIE4_CHECK +PCIE4_PATH=composed +A3_SEED="$s" > "$OUTD/$c.seed$s.log" 2>&1)
  local rc=$? l=$OUTD/$c.seed$s.log
  if [ $rc -eq 0 ] && grep -q '^PCIE4: PASS' "$l" && grep -q '^CHK-TL: PASS' "$l" && grep -q '^A3: PASS' "$l" && grep -q '^A3MON: armed' "$l" && ! grep -q 'A3MON-VIOLATION' "$l"; then
    echo "[$c seed $s] PASS $(grep -m1 -o 'sys_rst_n released at [0-9]*' "$l") $(grep -m1 -o '[0-9]* axi_aclk edges' "$l")"
  else
    echo "[$c seed $s] FAIL rc=$rc ($l)"
  fi
}
export -f one
export OUT_ROOT OUTD CPUS RUN_TIMEOUT
for c in $CFGS; do for s in $(seq 1 "$N"); do echo "$c $s"; done; done | xargs -P "$PAR" -L1 bash -c 'one $0 $1' > "$OUTD/summary.txt"
sort -V "$OUTD/summary.txt"
total=$(wc -l < "$OUTD/summary.txt")
pass=$(grep -c ' PASS ' "$OUTD/summary.txt")
rc=0
for c in $CFGS; do
  k=$(grep "^\[$c seed" "$OUTD/summary.txt" | grep -o 'released at [0-9]*' | sort -u | wc -l)
  [ "$k" -gt 1 ] || { echo "sweep $c: the seeds all released the reset at the same time (degenerate sweep)"; rc=1; }
done
echo "axipcie3 sweep: $pass of $total runs PASS (configs: $CFGS, seeds 1..$N)"
[ "$pass" = "$total" ] && [ "$total" -gt 0 ] && [ $rc = 0 ]
