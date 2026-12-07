#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Seed sweep: every run of tools/hdmi2/run_all.sh (clean runs and fault runs, expectations unchanged) once per seed 1..N with +SEED=seed. A testbench must change its stimulus
# (payload, gaps, start delays, SCDC / DDC timing inside the legal ranges) with +SEED; `tools/hdmi2/seedcheck.sh` proves two seeds differ. The builds must exist: run
# tools/hdmi2/run_all.sh once first with the SAME OUT_ROOT. Ends with a count; exits 1 unless every run of every seed matched.
# Usage: tools/hdmi2/sweep.sh [N, default 20] [config ...]      Env: as run_all.sh (OUT_ROOT, CPUS, HDMI_TARGET_PREFIX)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
N=${1:-20}
[ $# -gt 0 ] && shift
CFG=("$@")
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/hdmi2/out}
ok=0; bad=0
for seed in $(seq 1 "$N"); do
  res=$(SEED=$seed SKIP_BUILD=1 OUT_ROOT="$OUT_ROOT" "$HERE/tools/hdmi2/run_all.sh" "${CFG[@]}" 2>&1 | grep -E "MISMATCH|runs matching")
  echo "seed $seed: $(echo "$res" | tail -1)"
  echo "$res" | grep MISMATCH | cut -c1-240
  n=$(echo "$res" | sed -n 's/.*runs matching their expectation: \([0-9]*\), not: \([0-9]*\).*/\1 \2/p')
  read -r a b <<< "$n"
  ok=$((ok + ${a:-0})); bad=$((bad + ${b:-1}))
done
echo "sweep: $N seeds, runs matching: $ok, not: $bad"
[ "$ok" -gt 0 ] && [ "$bad" = 0 ]
