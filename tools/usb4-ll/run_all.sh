#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every usb4-ll end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/usb4-ll/run_all.sh [config-name ... | sweep]     (default: all configs and all their runs; `sweep`: the 20-seed sweep)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/usb4ll/out), CPUS (default 1-15,17-31), RUN_TIMEOUT (per run, default 900 s), SKIP_BUILD=1, SEEDS (default 20), RUN_AS (address-space cap of every run, default 8 GiB).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "USB4LL E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "USB4LL E2E FAIL" and the line "USB4LL RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted): the injected defect was caught by its own
#                   rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/usb4ll/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-15,17-31}
SEEDS=${SEEDS:-20}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters. TSCALE 20 divides the timers of 1 ms and above by 20 (defined here, README); the specification values need TSCALE=1 (config `spec`).
CONFIGS=(
  "sv|-G PARTNER=0 -G RSFEC=0 -G GEN3=1 -G LANES=1"
  "svclx|-G PARTNER=0 -G RSFEC=0 -G GEN3=1 -G LANES=1 -G CL1=1 -G CLX_US=20 -G CLX_EXIT_US=30"
  "g3|-G PARTNER=1 -G RSFEC=0 -G LANES=1"
  "g3fec|-G PARTNER=1 -G RSFEC=1 -G LANES=1"
  "g3x2|-G PARTNER=1 -G RSFEC=1 -G LANES=2 -G BOND=1"
  "g2|-G PARTNER=1 -G GEN3=0 -G RSFEC=0 -G LANES=1"
  "g2x2|-G PARTNER=1 -G GEN3=0 -G RSFEC=1 -G LANES=2 -G BOND=1"
  "g4|-G PARTNER=1 -G GEN4=1 -G CABLE_GEN4=1 -G LANES=2 -G WATCH_US=60000"
  "cl1|-G PARTNER=1 -G RSFEC=0 -G LANES=1 -G CL1=1 -G CLX_US=20 -G CLX_EXIT_US=30"
  "cl1fec|-G PARTNER=1 -G RSFEC=1 -G LANES=1 -G CL1=1 -G CLX_US=20 -G CLX_EXIT_US=30"
  "cl2|-G PARTNER=1 -G RSFEC=0 -G LANES=1 -G CL1=1 -G CL2=1 -G CLX_US=20 -G CLX_EXIT_US=30"
  "cl0s|-G PARTNER=1 -G RSFEC=0 -G LANES=1 -G CL0S=1 -G CLX_US=20 -G CLX_EXIT_US=30"
  "clx2|-G PARTNER=1 -G RSFEC=1 -G LANES=2 -G BOND=1 -G CL1=1 -G CLX_US=20 -G CLX_EXIT_US=30"
  "g4clx|-G PARTNER=1 -G GEN4=1 -G CABLE_GEN4=1 -G LANES=2 -G CL1=1 -G CL2=1 -G CLX_US=20 -G CLX_EXIT_US=30 -G CLXB_US=20 -G WATCH_US=60000"
  "g4rec|-G PARTNER=1 -G GEN4=1 -G CABLE_GEN4=1 -G LANES=2 -G REC_US=30 -G TSCALE=5 -G WATCH_US=60000"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated; empty: none)
NEED="cl0,rx_bytes>=64"
RUNS=(
  "sv|PASS||$NEED"
  "sv|FAIL:U4L-C3|+FAULT=1"
  "sv|FAIL:U4L-C1|+FAULT=2"
  "sv|FAIL:U4L-T3|+FAULT=3"
  "sv|FAIL:U4L-I6|+FAULT=4"
  "sv|FAIL:U4L-I5|+FAULT=5"
  "sv|FAIL:U4L-I1|+FAULT=6"
  "sv|FAIL:U4L-C2|+FAULT=7"
  "sv|FAIL:U4L-I2|+FAULT=10"
  "svclx|PASS||$NEED,clx_in>=1,clx_out>=1"
  "svclx|FAIL:U4L-L2|+FAULT=8"
  "svclx|FAIL:U4L-L9|+FAULT=9"
  "g3|PASS||$NEED"
  "g3fec|PASS||$NEED"
  "g3x2|PASS||$NEED"
  "g2|PASS||$NEED"
  "g2x2|PASS||$NEED"
  "g4|PASS||$NEED"
  "cl1|PASS||$NEED,clx_in>=1,clx_out>=1"
  "cl1fec|PASS||$NEED,clx_in>=1,clx_out>=1"
  "cl2|PASS||$NEED,clx_in>=1,clx_out>=1"
  "cl0s|PASS||$NEED,clx_in>=1,clx_out>=1"
  "clx2|PASS||$NEED,clx_in>=1,clx_out>=1"
  "g4clx|PASS||$NEED,clx_in>=1,clx_out>=1"
  "g4clx|FAIL:U4L-H1|+U4L_FAULT=38"
  "g4clx|FAIL:U4L-H2|+U4L_FAULT=39"
  "g4rec|PASS||$NEED,rec>=1"
  "g4rec|FAIL:U4L-R1|+U4L_FAULTB=34"
  "g4rec|FAIL:U4L-R1|+U4L_FAULTB=35"
  "g4rec|FAIL:U4L-R2|+U4L_FAULT=36 +U4L_FAULTB=37"
)

want=()
SWEEP=0
for w in "$@"; do if [ "$w" = sweep ]; then SWEEP=1; else want+=("$w"); fi; done
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

run_one() {  # name expect pargs need
  local name=$1 expect=$2 pargs=$3 need=$4
  local log="$OUT_ROOT/$name.$(echo "$pargs" | tr -c 'A-Za-z0-9=\n' '_').log"
  # shellcheck disable=SC2086
  prlimit --as="${RUN_AS:-8589934592}" -- taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs > "$log" 2>&1
  local rules pass fail dog res
  rules=$(grep -m1 '^USB4LL RULES' "$log" | sed 's/^USB4LL RULES \[[^]]*\] *//')
  pass=$(grep -c '^USB4LL E2E PASS' "$log"); fail=$(grep -c '^USB4LL E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
  case "$expect" in
    PASS)
      if [ "$pass" = 1 ] && [ "$fail" = 0 ] && ! grep -q 'VIOLATION' "$log"; then
        res="match"
        for k in $(echo "$need" | tr ',' ' '); do
          local min=1
          case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
          local v
          v=$(grep -m1 '^USB4LL E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
          if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
        done
      else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
    FAIL:*)
      local ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' ' ')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  local line="$name $pargs -> expect $expect: $res"
  echo "$line" | tee -a "$SUMMARY"
  case "$res" in match) n_ok=$((n_ok+1)) ;; *) n_bad=$((n_bad+1)); grep -m2 -E '^USB4LL (E2E|VIOLATION)' "$log" | sed 's/^/    /' | tee -a "$SUMMARY" ;; esac
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; args=${c#*|}
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/usb4-ll/build.sh" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  if [ "$SWEEP" = 1 ]; then
    for s in $(seq 1 "$SEEDS"); do run_one "$name" PASS "+U4L_SEED=$s +U4L_QUIET" "$NEED"; done
    continue
  fi
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    run_one "$name" "$expect" "$pargs" "$need"
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_bad" = 0 ]
