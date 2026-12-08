#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The seed sweep of the HMC end-to-end matrix: tools/hmc/run_all.sh once per seed with SKIP_BUILD=1, reusing the builds the SAME OUT_ROOT holds (run `tools/hmc/run_all.sh` once
# first, with that OUT_ROOT, to build every config). Seed 0 is the run_all default, so the sweep is seeds 1 .. N.
# Usage: tools/hmc/sweep.sh [first-seed [last-seed]]        (default 1 20)
# Env: SWEEP_OUT (the sweep.txt path; two sweeps over disjoint seed ranges can run at once with different SWEEP_OUT), OUT_ROOT (REQUIRED: the one run_all.sh built into), plus everything run_all.sh reads (JOBS, CPUS, RUN_TIMEOUT). Per seed the run logs are $OUT_ROOT/*.s<n>.*.log, the summary $OUT_ROOT/summary.seed<n>.txt and the
# summary line of each seed is appended to $OUT_ROOT/sweep.txt. Exit 1 when any seed has a mismatch or ran nothing.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
[ -n "${OUT_ROOT:-}" ] || { echo "OUT_ROOT must be the directory run_all.sh built into" >&2; exit 2; }
[ -d "$OUT_ROOT/base/obj" ] || { echo "no build in $OUT_ROOT (run tools/hmc/run_all.sh with this OUT_ROOT first)" >&2; exit 2; }
FIRST=${1:-1}
LAST=${2:-20}
SWEEP_OUT=${SWEEP_OUT:-$OUT_ROOT/sweep.txt}
: > "$SWEEP_OUT"
bad=0
total_ok=0
for seed in $(seq "$FIRST" "$LAST"); do
  SKIP_BUILD=1 SEED=$seed SUMMARY="$OUT_ROOT/summary.seed$seed.txt" "$HERE/tools/hmc/run_all.sh" > "$OUT_ROOT/run_all.seed$seed.log" 2>&1
  rc=$?
  line=$(tail -1 "$OUT_ROOT/run_all.seed$seed.log")
  echo "seed $seed rc=$rc: $line" | tee -a "$SWEEP_OUT"
  ok=$(echo "$line" | sed -nE 's/.*matching their expectation: ([0-9]+), not: ([0-9]+).*/\1/p')
  nb=$(echo "$line" | sed -nE 's/.*matching their expectation: ([0-9]+), not: ([0-9]+).*/\2/p')
  [ -n "$ok" ] && [ "$ok" -gt 0 ] && [ "${nb:-1}" = 0 ] && [ "$rc" = 0 ] && total_ok=$((total_ok + ok)) || bad=$((bad + 1))
done
echo "sweep seeds $FIRST..$LAST: $total_ok runs matched, $bad seeds with a mismatch or no runs" | tee -a "$SWEEP_OUT"
[ "$bad" = 0 ]
