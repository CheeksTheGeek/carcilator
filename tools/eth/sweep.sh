#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Seed sweep: every run of tools/eth/run_all.sh (clean runs and fault runs, expectations unchanged) once per seed 1..N with +SEED=seed, which changes the payload octets, the gaps between frames,
# the start delays, the launch delays of the xMII pins, the MDIO station and PHY delays and the MDC shape inside their legal ranges, and the block misalignment of the PCS receive runs.
# The builds of run_all.sh must exist (it is run once without a seed first). Ends with a count; exits 1 unless every run of every seed matched.
# Usage: tools/eth/sweep.sh [N, default 20]       Env: as run_all.sh (OUT_ROOT, CPUS, JOBS, ETH_TARGET_PREFIX)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
N=${1:-20}
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/eth/out}
ok=0; bad=0
for seed in $(seq 1 "$N"); do
  res=$(SEED=$seed SKIP_BUILD=1 OUT_ROOT="$OUT_ROOT" "$HERE/tools/eth/run_all.sh" 2>&1 | grep -E "MISMATCH|runs matching")
  echo "seed $seed: $(echo "$res" | tail -1)"
  echo "$res" | grep MISMATCH | cut -c1-240
  n=$(echo "$res" | sed -n 's/.*runs matching their expectation: \([0-9]*\), not: \([0-9]*\).*/\1 \2/p')
  set -- $n
  ok=$((ok + ${1:-0})); bad=$((bad + ${2:-1}))
done
echo "sweep: $N seeds, runs matching: $ok, not: $bad"
[ "$ok" -gt 0 ] && [ "$bad" = 0 ]
