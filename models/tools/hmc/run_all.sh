#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every HMC end-to-end configuration under Carcilator (Rust host + rule checker against the SV reference cube) and check the outcome lines.
# Usage: tools/hmc/run_all.sh [config-name ...]        (default: all configs and all their runs)
# SEED=n (a sweep): every run gets +SEED=n (other request stream, other addresses and data); every expectation stays the same.
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/hmc2/out), RUN_TIMEOUT (per run, default 300 s), CPUS (taskset list, default 1-15,17-31), SKIP_BUILD=1 (reuse the builds of the SAME
#      OUT_ROOT), HMC_TARGET_PREFIX (Carcilator target dir prefix), JOBS (parallel runs, default 4, at most 6).
# One build per CONFIG (build-time parameters of tb_hmc); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            "HMC E2E PASS", an empty "HMC RULES" line, no VIOLATION line, and every counter named in the run's counter field positive in the PASS line
#   FAIL:<IDS>      "HMC E2E FAIL" and the "HMC RULES" line lists EXACTLY the rule ids given (the injected defect was caught by its own rule and by nothing else); a line
#                   with "watchdog:" (a timeout) is never a catch
# Every run is memory capped (prlimit) and bounded (timeout). Every run prints "match" or "MISMATCH", and the script ends with a count; it exits 1 when nothing ran or anything mismatched.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/hmc2/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-300}
CPUS=${CPUS:-1-15,17-31}
JOBS=${JOBS:-4}
[ "$JOBS" -le 6 ] || JOBS=6
mkdir -p "$OUT_ROOT"
SUMMARY=${SUMMARY:-$OUT_ROOT/summary.txt}
: > "$SUMMARY"

# name | build-time parameters of tb_hmc (cube: DENS 0/1 = 4/8 GB, BLOCK 0..3 = 32..256 B, LFAULT = link layer fault, LAG_NULL = clocks of the cube's NULL FLITs behind the host's)
CONFIGS=(
  "base|-G PWR=3"
  "g8|-G PWR=0 -G DENS=1 -G BLOCK=2"
  "lf1|-G PWR=0 -G LFAULT=1"
  "lf2|-G PWR=0 -G LFAULT=2"
  "lf3|-G PWR=0 -G LFAULT=3"
  "lf4|-G PWR=0 -G LFAULT=4"
  "lag|-G PWR=0 -G LAG_NULL=2000000"
  "b256|-G PWR=0 -G BLOCK=3"
  "r11|-G PWR=0 -G REV=1"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated)
RUNS=(
  "base|PASS||requests>=300,completed>=200,reqpk>=300,rsppk>=300,atomics>=20,reads_checked>=100,trains>=3,phy_trainings>=3,ts1_chars>=100"
  "base|PASS|+FLIPH=40|retries>=1,replayed>=1,irtry>=1,flips>=1"
  "base|PASS|+FLIPC=40|retries>=1,replayed>=1,irtry>=1,flips>=1"
  "base|PASS|+PWR=1|trains>=2"
  "base|PASS|+PWR=2|trains>=2"
  "base|PASS|+PWR=0 +TOTAL=1000|requests>=1000,trains>=1"
  "g8|PASS||requests>=300,reads_checked>=100,atomics>=20"
  "base|PASS|+CLASS=1|cmds_issued>=8,cmds_done>=8,rsp_kinds>=1,requests>=300"
  "base|PASS|+CLASS=2|cmds_issued>=8,requests>=300"
  "base|PASS|+CLASS=3|cmds_issued>=8,cmds_done>=8,rsp_kinds>=1,reads_checked>=250"
  "base|PASS|+CLASS=4|cmds_issued>=3,cmds_done>=3,rsp_kinds>=3"
  "base|PASS|+CLASS=5|cmds_issued>=8,cmds_done>=5,rsp_kinds>=2,atomics>=100"
  "base|PASS|+CLASS=6|cmds_issued>=5,cmds_done>=5,rsp_kinds>=1,atomics>=250"
  "base|PASS|+CLASS=7|cmds_issued>=8,cmds_done>=8,rsp_kinds>=2,atomics>=250"
  "base|PASS|+CLASS=8|cmds_issued>=4,cmds_done>=3,rsp_kinds>=2,atomics>=150"
  "b256|PASS|+CLASS=9|cmds_issued>=3,cmds_done>=2,rsp_kinds>=2,requests>=300"
  "base|PASS|+PWR=2 +RESUME=1|trains>=2,requests>=300,completed>=200,reads_checked>=100"
  "base|FAIL:HMC-PS1|+PWR=2 +SLEEPQ=1"
  "base|FAIL:HMC-PS2|+PWR=2 +SLEEPQ=2"
  "base|PASS|+PWR=0 +DOWN=1|trains>=1,requests>=300,completed>=200"
  "base|FAIL:HMC-PS3|+PWR=0 +DOWN=1 +FAULT=16"
  "base|FAIL:HMC-PK6|+FAULT=1"
  "base|FAIL:HMC-PK7|+FAULT=2"
  "base|FAIL:HMC-PK8|+FAULT=3"
  "base|FAIL:HMC-TX1|+FAULT=4"
  "base|FAIL:HMC-TX2|+FAULT=5"
  "base|FAIL:HMC-TX3|+FAULT=6"
  "base|FAIL:HMC-TX4|+FAULT=7"
  "base|FAIL:HMC-TX6|+FAULT=8"
  "base|FAIL:HMC-TX7|+FAULT=9"
  "base|FAIL:HMC-PW1|+FAULT=13 +PWR=2"
  "base|FAIL:HMC-PW6|+FAULT=14 +PWR=2"
  "base|FAIL:HMC-PW8|+FAULT=15 +PWR=2"
  "base|FAIL:HMC-PW2|+RST_PS=10000"
  "base|FAIL:HMC-PW4|+PWR=1 +LRP_NS=50"
  "base|FAIL:HMC-PW5|+PWR=2 +SLEEP_NS=500000"
  "base|FAIL:HMC-PW7|+PWR=3 +OP_NS=300000"
  "lf1|FAIL:HMC-LK5|+FLIPH=40"
  "lf2|FAIL:HMC-LK8|+FLIPC=40"
  "lf3|FAIL:HMC-LK6|+FLIPC=40"
  "lf4|FAIL:HMC-LK4|+FLIPC=40"
  "base|FAIL:HMC-LK5|+HQ=1 +FLIPC=40"
  "base|FAIL:HMC-LK8|+HQ=2 +FLIPH=40"
  "base|FAIL:HMC-LK6|+HQ=3 +FLIPH=40"
  "base|FAIL:HMC-LK7|+HQ=4 +FLIPH=40"
  "base|PASS|+PHYO=1|phy_trainings>=3,ts1_chars>=100,inverted_lanes>=8,sv_rx_rev>=1,sv_rx_inv>=4"
  "base|PASS|+TS1HOLD=2|ts1_chars>=100"
  "base|PASS|+TS1HOLD=4|ts1_chars>=100"
  "base|FAIL:HMC-PH1|+PHYF=1"
  "base|FAIL:HMC-PH1|+PHYF=2"
  "base|FAIL:HMC-PH2|+PHYF=3"
  "base|FAIL:HMC-PH2|+PHYF=4"
  "base|FAIL:HMC-PH3|+PHYF=5"
  "base|FAIL:HMC-PH3|+PHYF=6"
  "base|FAIL:HMC-PH4|+PHYF=7"
  "base|FAIL:HMC-PH4|+PHYF=8"
  "base|FAIL:HMC-PH5|+PHYF=9"
  "base|FAIL:HMC-PH5|+PHYF=10"
  "base|FAIL:HMC-PH5|+PHYF=12"
  "base|FAIL:HMC-PH4|+PHYF=14"
  "lag|FAIL:HMC-IN4|"
  "r11|PASS||requests>=300,completed>=200,reqpk>=300,rsppk>=300,atomics>=10,reads_checked>=100,trains>=1"
  "r11|PASS|+SEED=3|requests>=300,completed>=200,atomics>=10,reads_checked>=100"
  "r11|PASS|+FLIPH=40|retries>=1,replayed>=1,irtry>=1,flips>=1"
  "r11|PASS|+FLIPC=40|retries>=1,replayed>=1,irtry>=1,flips>=1"
  "r11|PASS|+PWR=3|trains>=3,requests>=300"
  "r11|PASS|+PWR=2 +RESUME=1|trains>=2,requests>=300,completed>=200"
  "r11|PASS|+CLASS=1|cmds_issued>=8,cmds_done>=8,rsp_kinds>=1"
  "r11|PASS|+CLASS=2|cmds_issued>=8"
  "r11|PASS|+CLASS=3|cmds_issued>=8,cmds_done>=8,reads_checked>=250"
  "r11|PASS|+CLASS=4|cmds_issued>=3,cmds_done>=3,rsp_kinds>=3"
  "r11|PASS|+CLASS=5|cmds_issued>=4,cmds_done>=2,atomics>=100"
  "r11|PASS|+CLASS=8|cmds_issued>=2,cmds_done>=1,atomics>=100"
  "r11|FAIL:HMC-PK6|+FAULT=1"
  "r11|FAIL:HMC-PK8|+FAULT=3"
  "r11|FAIL:HMC-TX1|+FAULT=4"
  "r11|FAIL:HMC-TX1|+FAULT=4 +SEED=7"
  "r11|FAIL:HMC-TX2|+FAULT=5"
  "r11|FAIL:HMC-TX3|+FAULT=6"
  "r11|FAIL:HMC-TX4|+FAULT=7"
  "r11|FAIL:HMC-TX6|+FAULT=8"
  "r11|FAIL:HMC-TX7|+FAULT=9"
  "r11|FAIL:HMC-PW1|+FAULT=13 +PWR=2"
  "r11|FAIL:HMC-PW6|+FAULT=14 +PWR=2"
  "r11|FAIL:HMC-PW8|+FAULT=15 +PWR=2"
  "r11|FAIL:HMC-PS1|+PWR=2 +SLEEPQ=1"
  "r11|FAIL:HMC-PS2|+PWR=2 +SLEEPQ=2"
  "r11|FAIL:HMC-LK5|+HQ=1 +FLIPC=40"
  "r11|FAIL:HMC-LK8|+HQ=2 +FLIPH=40"
  "r11|FAIL:HMC-LK6|+HQ=3 +FLIPH=40"
  "r11|FAIL:HMC-LK7|+HQ=4 +FLIPH=40"
)

selected() {
  [ $# -eq 1 ] && return 0
  local n=$1; shift
  local a
  for a in "$@"; do [ "$a" = "$n" ] && return 0; done
  return 1
}

# judge <log> <expect> <need>: prints "match" or "MISMATCH ..."
judge() {
  local log=$1 expect=$2 need=$3 rules pass fail dog res
  rules=$(grep -h '^HMC RULES' "$log" | head -1 | sed 's/^[^]]*\] *//')
  pass=$(grep -c '^HMC E2E PASS' "$log")
  fail=$(grep -c '^HMC E2E FAIL' "$log")
  dog=$(grep -c 'E2E FAIL.*watchdog:' "$log")
  case "$expect" in
    PASS)
      res="match"
      if [ "$pass" != 1 ] || [ "$fail" != 0 ] || [ -n "$rules" ] || grep -q '^HMC VIOLATION' "$log"; then
        res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"
      else
        local c line v
        line=$(grep -h '^HMC E2E PASS' "$log" | head -1)
        for c in $(echo "$need" | tr ',' ' '); do
          name=${c%%>=*}; min=${c##*>=}
          v=$(echo "$line" | sed -nE "s/.* $name=([0-9]+).*/\1/p")
          if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $name=${v:-none} < $min)"; fi
        done
      fi ;;
    FAIL:*)
      local ids
      ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' '\n' | LC_ALL=C sort | tr '\n' ' ' | sed 's/ $//')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  echo "$res"
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  IFS='|' read -r name args <<< "$c"
  selected "$name" "$@" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=${BUILD_CPUS:-2} "$HERE/tools/hmc/build.sh" tb_hmc "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  pids=(); logs=()
  flush() {
    local i
    for i in "${!pids[@]}"; do wait "${pids[$i]}" 2>/dev/null; done
    pids=()
  }
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    log="$OUT_ROOT/$name.s${SEED:-0}.$(echo "$expect$pargs" | tr -c 'A-Za-z0-9=\n' '_').log"
    # shellcheck disable=SC2086
    ( taskset -c "$CPUS" prlimit --as=8589934592 -- timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs ${SEED:+"+SEED=$SEED"} > "$log" 2>&1 ) &
    pids+=($!); logs+=("$log|$expect|$need|$name $pargs")
    if [ ${#pids[@]} -ge "$JOBS" ]; then flush; fi
  done
  flush
  for e in "${logs[@]}"; do
    IFS='|' read -r log expect need label <<< "$e"
    res=$(judge "$log" "$expect" "$need")
    echo "$label -> expect $expect: $res" | tee -a "$SUMMARY"
    case "$res" in match) n_ok=$((n_ok+1)) ;; *) n_bad=$((n_bad+1)) ;; esac
    grep -m1 -E '^HMC E2E (PASS|FAIL)' "$log" | sed 's/^/    /' | cut -c1-200 | tee -a "$SUMMARY"
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_ok" -gt 0 ] || { echo "no run executed (unknown config name or empty selection): failing" | tee -a "$SUMMARY" >&2; exit 1; }
[ "$n_bad" = 0 ]
