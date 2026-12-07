#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Seed sweep: every run of tools/tsn/run_all.sh (clean runs and fault runs, expectations unchanged) once per seed 1 .. N. A seed selects the generated variant of every port scenario
# (tools/tsn/sched_seeds.txt: gate schedule, shaper rates, stream filters / gates / meters, Talker streams, hold / release windows, re-configurations, traffic), shifts the schedule by
# 5 x (seed mod 7) columns, changes the payload octets, and gives the gPTP benches their link delay, the peer's frequency error (either sign) and offset (run_all.sh seedargs).
# The builds of run_all.sh must exist (it is run once without a seed first, with the SAME OUT_ROOT) and were built from the same sched_seeds.txt. Ends with a count; exits 1 unless
# every run of every seed matched.
# Usage: tools/tsn/sweep.sh [N, default 20]       Env: as run_all.sh (OUT_ROOT, CPUS, JOBS, TSN_TARGET_PREFIX); FIRST=k starts at seed k (a resume)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
N=${1:-20}
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/tsn/out}
ok=0; bad=0
for seed in $(seq "${FIRST:-1}" "$N"); do
  res=$(SEED=$seed SKIP_BUILD=1 OUT_ROOT="$OUT_ROOT" "$HERE/tools/tsn/run_all.sh" 2>&1 | grep -E "MISMATCH|runs matching")
  echo "seed $seed: $(echo "$res" | tail -1)"
  echo "$res" | grep MISMATCH | cut -c1-240
  n=$(echo "$res" | sed -n 's/.*runs matching their expectation: \([0-9]*\), not: \([0-9]*\).*/\1 \2/p')
  set -- $n
  ok=$((ok + ${1:-0})); bad=$((bad + ${2:-1}))
done
echo "sweep: $N seeds, runs matching: $ok, not: $bad"
[ "$ok" -gt 0 ] && [ "$bad" = 0 ]
