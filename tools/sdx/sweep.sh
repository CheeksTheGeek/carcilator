#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Seed sweep of the sdx end-to-end runs: every selected PASS run of tools/sdx/run_all.sh is repeated with +SDX_SEED=1 .. N (N default 20) on the binaries
# run_all.sh built. A non-zero seed varies what the specifications leave free (sdx::seed: NCR, read gap, write busy, NCC / NWR, driver pacing); the sweep
# fails when a seed's run does not PASS, when a run was not executed, or when all seeds of a run give the same PASS time (a sweep of identical runs).
# Usage: tools/sdx/sweep.sh [N] [config-or-run ...]      (run the same filter names as run_all.sh; default: every PASS run)
# Env: OUT_ROOT (the SAME dir run_all.sh built into), CPUS, RUN_TIMEOUT, RUN_MEM_GB, PAR (default 4), SWEEP_FAULTS=1 (also repeat the ONLY:<rule> fault runs:
#      they must still be caught by exactly their rule under every seed), SWEEP_OUT (logs, default $OUT_ROOT/sweep).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/sdx/out}
CPUS=${CPUS:-1-15,17-31}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
RUN_MEM_GB=${RUN_MEM_GB:-16}
PAR=${PAR:-4}
N=${1:-20}
[ $# -gt 0 ] && shift
SWEEP_OUT=${SWEEP_OUT:-$OUT_ROOT/sweep}
mkdir -p "$SWEEP_OUT"
FILTER=("$@")
want() {
  [ "${#FILTER[@]}" -eq 0 ] && return 0
  for f in "${FILTER[@]}"; do if [ "$f" = "$1" ] || [ "$f" = "$2" ]; then return 0; fi; done
  return 1
}
mapfile -t RUNS < <(SDX_LIST=1 "$HERE/tools/sdx/run_all.sh")
[ "${#RUNS[@]}" -gt 0 ] || { echo "SDX sweep: FAIL no runs listed"; exit 1; }
rc=0
total=0
i=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  tag="$name.$i"
  want "$name" "$tag" || continue
  case "$expect" in
    PASS) ;;
    ONLY:*) [ "${SWEEP_FAULTS:-0}" = 1 ] || continue ;;
    *) continue ;;
  esac
  [ -x "$OUT_ROOT/$name/obj/Vtb" ] || { echo "FAIL $tag: no binary $OUT_ROOT/$name/obj/Vtb (run tools/sdx/run_all.sh first, same OUT_ROOT)"; rc=1; continue; }
  total=$((total + 1))
  running=0
  for seed in $(seq 1 "$N"); do
    log="$SWEEP_OUT/$tag.seed$seed.log"
    (
      # shellcheck disable=SC2086
      (cd "$OUT_ROOT/$name" && taskset -c "$CPUS" timeout "$RUN_TIMEOUT" prlimit --as=$((RUN_MEM_GB * 1024 * 1024 * 1024)) -- ./obj/Vtb $args +SDX_SEED=$seed) > "$log" 2>&1
      if [ "${expect%%:*}" = PASS ]; then
        if grep -q "E2E PASS$" "$log" && ! grep -q "VIOLATION \[\|E2E FAIL\|watchdog" "$log"; then echo ok > "$log.res"; else echo bad > "$log.res"; fi
      else
        rule=${expect#ONLY:}
        seen=$(grep -o "VIOLATION \[[^]]*\] SDX-[A-Z0-9]*" "$log" | awk '{print $NF}' | sort -u | tr '\n' ' ')
        if grep -q "E2E FAIL" "$log" && ! grep -q "watchdog" "$log" && [ "$seen" = "$rule " ]; then echo ok > "$log.res"; else echo "bad ($seen)" > "$log.res"; fi
      fi
    ) &
    running=$((running + 1))
    if [ "$running" -ge "$PAR" ]; then wait -n; running=$((running - 1)); fi
  done
  wait
  ok=0
  times=""
  for seed in $(seq 1 "$N"); do
    log="$SWEEP_OUT/$tag.seed$seed.log"
    if [ "$(cat "$log.res" 2>/dev/null)" = ok ]; then ok=$((ok + 1)); else echo "FAIL $tag seed $seed [$args]: $(cat "$log.res" 2>/dev/null) (see $log)"; rc=1; fi
    t=$(grep -m1 -o "E2E PASS \[[^]]*\] t=[0-9]*" "$log" | sed 's/.*t=//')
    times="$times ${t:-x}"
  done
  distinct=$(echo "$times" | tr ' ' '\n' | grep -v '^$' | sort -u | wc -l)
  echo "$tag [$args] expect $expect: $ok/$N seeds ok, $distinct distinct end times (ps):$(echo "$times" | tr ' ' '\n' | grep -v '^$' | sort -un | head -4 | tr '\n' ' ')..."
  if [ "${expect%%:*}" = PASS ] && [ "$distinct" -lt 2 ]; then echo "FAIL $tag: all $N seeds ended at the same time: the seed perturbs nothing"; rc=1; fi
  [ "$ok" -eq "$N" ] || rc=1
done
echo "SDX sweep: $total runs x $N seeds"
if [ "$total" -eq 0 ]; then echo "SDX sweep: FAIL no run was selected"; exit 1; fi
[ $rc -eq 0 ] && echo "SDX sweep: PASS" || echo "SDX sweep: FAIL"
exit $rc
