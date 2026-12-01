#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every USB Type-C / USB PD end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/usbpd/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/usbpd/out), CPUS (default 1-15,17-31), PAR (parallel runs, default 6), RUN_TIMEOUT (per run, default 900 s), SKIP_BUILD=1,
#      SEEDS (a list of seeds for the seed sweep, e.g. "1 2 3"; the sweep runs the PASS runs of the configs with +SEED variation: the partner's seed picks its Type-C timers inside
#      their windows and its policy timers inside theirs).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "USBPD E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "USBPD E2E FAIL" and the line "USBPD RULES [..] <ids>" lists EXACTLY the rule IDs given (comma separated, sorted): the injected defect was caught by its own
#                   rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/usbpd/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-15,17-31}
PAR=${PAR:-6}
SEEDS=${SEEDS:-}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters (ROLE: the DUT, LP_ROLE: the partner; 0 Source, 1 Sink, 2 DRP)
CONFIGS=(
  "s2k|-G ROLE=0 -G LP_ROLE=1"
  "k2s|-G ROLE=1 -G LP_ROLE=0"
  "d2d|-G ROLE=2 -G LP_ROLE=2"
  "s2kf|-G ROLE=0 -G LP_ROLE=1 -G FLIP=1"
  "k2sf|-G ROLE=1 -G LP_ROLE=0 -G FLIP=1 -G PLUG_RA=0"
  "s2d|-G ROLE=0 -G LP_ROLE=2"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated; empty: none)
N="contracts"
RUNS=(
  "s2k|PASS|+RUN_MS=1500|$N,frames>=8"
  "s2k|PASS|+SCEN=gsc +RUN_MS=2500|$N,msgs>=6"
  "s2k|PASS|+SCEN=dr +RUN_MS=2500 +EXPECT=3|$N,swapped_dr"
  "s2k|PASS|+SCEN=vc +RUN_MS=2500|$N,msgs>=6"
  "s2k|PASS|+SCEN=soft +RUN_MS=4000 +EXPECT=65|$N,contracts>=1"
  "s2k|PASS|+SCEN=reserved +RUN_MS=2000|$N"
  "s2k|PASS|+SCEN=di +RUN_MS=4000 +EXPECT=3|$N,swapped_dr"
  "s2k|PASS|+SCEN=scext +RUN_MS=2000|$N"
  "s2k|PASS|+SCEN=req +RUN_MS=2500|$N"
  "s2k|PASS|+SCEN=bist +RUN_MS=2500 +EXPECT=129|$N,carrier"
  "s2k|PASS|+SCEN=bistbad +RUN_MS=2000|$N"
  "s2k|PASS|+SCEN=bisttd +RUN_MS=2000|$N"
  "s2k|PASS|+SCEN=hr +RUN_MS=5500 +EXPECT=17|contracts>=2,hard_reset"
  "s2k|PASS|+RACT=1 +RUN_MS=2500|$N"
  "s2k|PASS|+RACT=2 +RUN_MS=3500|$N"
  "s2k|PASS|+RACT=3 +RUN_MS=5500 +EXPECT=17|contracts>=2,hard_reset"
  "s2k|PASS|+RACT=4 +RUN_MS=2500|$N"
  "s2k|PASS|+RACT=5 +RUN_MS=2500|$N"
  "s2k|PASS|+RACT=6 +RUN_MS=2500|$N"
  "s2k|PASS|+RACT=7 +RUN_MS=2500|$N"
  "s2k|PASS|+RACT=8 +RUN_MS=2500|$N"
  "k2s|PASS|+RUN_MS=1500|$N,frames>=8"
  "k2s|PASS|+SCEN=gsc +RUN_MS=2500|$N"
  "k2s|PASS|+SCEN=dr +RUN_MS=2500 +EXPECT=3|$N,swapped_dr"
  "k2s|PASS|+SCEN=vc +RUN_MS=2500|$N"
  "k2s|PASS|+SCEN=soft +RUN_MS=4000 +EXPECT=65|$N"
  "k2s|PASS|+SCEN=hr +RUN_MS=5500 +EXPECT=17|contracts>=2,hard_reset"
  "k2s|PASS|+SCEN=epr +RUN_MS=2500|$N"
  "k2s|PASS|+SCEN=reserved +RUN_MS=2000|$N"
  "k2s|PASS|+RACT=1 +RUN_MS=2500|$N"
  "k2s|PASS|+RACT=2 +RUN_MS=3500|$N"
  "k2s|PASS|+RACT=3 +RUN_MS=5500 +EXPECT=17|contracts>=2,hard_reset"
  "k2s|PASS|+RACT=4 +RUN_MS=2500|$N"
  "k2s|PASS|+RACT=5 +RUN_MS=2500|$N"
  "k2s|PASS|+SNKMV=20000 +RUN_MS=1500|$N"
  "d2d|PASS|+RUN_MS=2000|$N"
  "d2d|PASS|+SCEN=dr +RUN_MS=3000 +EXPECT=3|$N"
  "d2d|PASS|+SCEN=prs +RUN_MS=3500|$N"
  "s2kf|PASS|+RUN_MS=1500|$N"
  "k2sf|PASS|+RUN_MS=1500|$N"
  "s2d|PASS|+RUN_MS=2000|$N"
)

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

# one run: writes "<line>" and the PASS / FAIL line to "$log.res"
do_run() {
  local name=$1 expect=$2 pargs=$3 need=$4 log=$5
  # shellcheck disable=SC2086
  taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs > "$log" 2>&1
  local rules pass fail dog res
  rules=$(grep -m1 '^USBPD RULES' "$log" | sed 's/^USBPD RULES \[[^]]*\] *//')
  pass=$(grep -c '^USBPD E2E PASS' "$log"); fail=$(grep -c '^USBPD E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
  case "$expect" in
    PASS)
      if [ "$pass" = 1 ] && [ "$fail" = 0 ] && ! grep -q 'VIOLATION' "$log"; then
        res="match"
        local k min v
        for k in $(echo "$need" | tr ',' ' '); do
          min=1
          case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
          v=$(grep -m1 '^USBPD E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
          if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
        done
      else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
    FAIL:*)
      local ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' ' ')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  { echo "$name $pargs -> expect $expect: $res"; grep -m2 -E '^USBPD E2E (PASS|FAIL)' "$log" | sed 's/^/    /'; } > "$log.res"
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; args=${c#*|}
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/usbpd/build.sh" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  logs=()
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    if [ -n "$SEEDS" ] && [ "$expect" != PASS ]; then continue; fi
    for seed in ${SEEDS:-""}; do
      sa=""; [ -n "$seed" ] && sa="+SEED=$seed"
      log="$OUT_ROOT/$name.$(echo "$pargs $sa" | tr -c 'A-Za-z0-9=\n' '_').log"
      rm -f "$log.res"
      do_run "$name" "$expect" "$pargs $sa" "$need" "$log" &
      logs+=("$log")
      while [ "$(jobs -rp | wc -l)" -ge "$PAR" ]; do wait -n; done
    done
  done
  wait
  for log in "${logs[@]}"; do
    cat "$log.res" | tee -a "$SUMMARY"
    if head -1 "$log.res" | grep -q ': match$'; then n_ok=$((n_ok+1)); else n_bad=$((n_bad+1)); fi
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_bad" = 0 ]
