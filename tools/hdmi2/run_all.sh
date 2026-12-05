#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every hdmi2 end-to-end configuration under Carcilator and check the outcome lines. Same contract as tools/hdmi/run_all.sh, plus:
#   * the CONFIGS / RUNS tables come from tools/hdmi2/configs.d/*.sh (one file per slice; each appends to the arrays `CONFIGS` and `RUNS`),
#   * every run is under `prlimit --as` and `timeout` (LANE-RULES), SEED=n adds +SEED=n to every run (sweep.sh).
# Usage: tools/hdmi2/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/hdmi2/out), RUN_TIMEOUT (per run, default 900 s), CPUS (default 2), SKIP_BUILD=1 (needs the SAME OUT_ROOT as the build),
#      SEED, HDMI_TARGET_PREFIX (Carcilator target dir prefix, default hdmi2).
# config lines:  name|kind|-G build parameters            (kind = tools/hdmi2/kinds.d/<kind>.sh)
# run lines:     config|expect|plusargs|counters that must be positive in the PASS line (comma separated, name>=N: at least N)|extra grep -E pattern
#   expect = PASS | FAIL:<IDS>   (FAIL needs the "HDMI RULES" line to be EXACTLY the ids: the injected defect is caught by its own rule and by nothing else; a watchdog never counts)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/hdmi2/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-2}
mkdir -p "$OUT_ROOT"
SUMMARY=${SUMMARY:-$OUT_ROOT/summary.txt}
: > "$SUMMARY"
CONFIGS=()
RUNS=()
for f in "$HERE"/tools/hdmi2/configs.d/*.sh; do
  [ -f "$f" ] || continue
  # shellcheck disable=SC1090
  . "$f"
done
[ ${#RUNS[@]} -gt 0 ] || { echo "no runs defined in tools/hdmi2/configs.d" >&2; exit 1; }

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  IFS='|' read -r name kind args <<< "$c"
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($kind $args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/hdmi2/build.sh" "$kind" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need extra <<< "$r"
    [ "$rc" = "$name" ] || continue
    sp=""; [ -n "${SEED:-}" ] && sp="+SEED=$SEED"
    log="$OUT_ROOT/$name.$(echo "$pargs" | tr -c 'A-Za-z0-9=\n' '_').${SEED:-0}.log"
    # shellcheck disable=SC2086
    taskset -c "$CPUS" prlimit --as=$((16*1024*1024*1024)) -- timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs $sp +HDMI_QUIET > "$log" 2>&1
    rules=$(grep -m1 '^HDMI RULES' "$log" | sed 's/^HDMI RULES \[[^]]*\] *//')
    pass=$(grep -c -E '^(HDMI|CEC|EARC) E2E PASS' "$log"); fail=$(grep -c -E '^(HDMI|CEC|EARC) E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
    case "$expect" in
      PASS)
        if [ "$pass" = 1 ] && [ "$fail" = 0 ] && [ -z "$rules" ] && ! grep -q -E 'VIOLATION|scoreboard' "$log"; then
          res="match"
          for k in $(echo "$need" | tr ',' ' '); do
            min=1
            case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
            v=$(grep -m1 -E '^(HDMI|CEC|EARC) E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
            if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
          done
          if [ "$res" = match ] && [ -n "${extra:-}" ] && ! grep -q -E -e "$extra" "$log"; then res="MISMATCH (pattern '$extra' not in the log)"; fi
        else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
      FAIL:*)
        ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' '\n' | LC_ALL=C sort | tr '\n' ' ' | sed 's/ $//')
        if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
    esac
    line="$name $pargs -> expect $expect: $res"
    echo "$line" | tee -a "$SUMMARY"
    case "$res" in match) n_ok=$((n_ok+1)) ;; *) n_bad=$((n_bad+1)) ;; esac
    grep -m2 -E '^(HDMI|CEC|EARC) E2E (PASS|FAIL)' "$log" | sed 's/^/    /' | tee -a "$SUMMARY"
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_ok" -gt 0 ] || { echo "no run executed (unknown config name or empty selection): failing" | tee -a "$SUMMARY" >&2; exit 1; }
[ "$n_bad" = 0 ]
