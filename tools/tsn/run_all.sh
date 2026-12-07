#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every TSN end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/tsn/run_all.sh [config-name ...]        (default: all configs and all their runs)
# SEED=n (a sweep, 1 .. 20): every run gets +SEED=n: the port scenarios become the generated variant n of tools/tsn/sched_seeds.txt (gate schedule, shaper rates, stream sets, traffic;
# the schedule also shifts by 5 x (n mod 7) columns and the payload octets change), the gPTP benches get a link delay, a peer frequency error and offset derived from n (seedargs below);
# every expectation stays the same.
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/tsn/out), RUN_TIMEOUT (per run, default 600 s), CPUS (taskset list, default 1-15,17-31), SKIP_BUILD=1 (reuse the builds of the SAME
#      OUT_ROOT), TSN_TARGET_PREFIX (Carcilator target dir prefix), JOBS (parallel runs per config, default 4, at most 6).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            "TSN E2E PASS", an empty "TSN RULES" line, no VIOLATION line, every counter named in the run's counter field positive in the PASS line (name>=N: at least N) and
#                   the extra pattern (a grep -E) present in the log
#   FAIL:<IDS>      "E2E FAIL" and the "TSN RULES" line lists EXACTLY the rule ids given: the injected defect was caught by its own rule and by nothing else; a watchdog line is
#                   never a pass of a fault run
# Every run is memory capped (prlimit) and bounded (timeout). Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count; it exits 1 when nothing ran.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/tsn/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
CPUS=${CPUS:-1-15,17-31}
JOBS=${JOBS:-4}
[ "$JOBS" -le 6 ] || JOBS=6
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | testbench | build-time parameters (SCN is the index of the scenario in tools/tsn/sched.txt: 0 gcl, 1 prio, 2 cbs, 3 cbsgate)
CONFIGS=(
  "gcl|tb_port|-G SCN=0"
  "prio|tb_port|-G SCN=1"
  "cbs|tb_port|-G SCN=2"
  "cbsgate|tb_port|-G SCN=3"
  "psfp|tb_port|-G SCN=4"
  "talker|tb_port|-G SCN=5"
  "pre|tb_port|-G SCN=6"
  "gptp|tb_gptp|-G LINK=100"
  "gptpfar|tb_gptp|-G LINK=160"
  "reconf|tb_port|-G SCN=7"
  "bmca|tb_gptp|-G BM=1 -G RUN_COLS=2600000 -G WATCH_US=40000"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated) | extra grep -E pattern
RUNS=(
  "gcl|PASS||frames>=15,enq>=16,gate_obs>=800"
  "gcl|FAIL:TSN-G1|+FAULT=1"
  "gcl|FAIL:TSN-G2|+FAULT=2"
  "gcl|FAIL:TSN-G3|+FAULT=3"
  "gcl|FAIL:TSN-G4|+FAULT=4"
  "gcl|FAIL:TSN-G5|+FAULT=5"
  "gcl|FAIL:TSN-S1|+FAULT=6"
  "gcl|FAIL:TSN-S2|+FAULT=7"
  "gcl|FAIL:TSN-S3|+FAULT=8"
  "gcl|FAIL:TSN-S4|+FAULT=9"
  "gcl|FAIL:TSN-U1|+FAULT=12"
  "prio|PASS||frames>=20,enq>=23"
  "prio|FAIL:TSN-S1|+FAULT=6"
  "prio|FAIL:TSN-S2|+FAULT=7"
  "prio|FAIL:TSN-S3|+FAULT=8"
  "prio|FAIL:TSN-S4|+FAULT=9"
  "cbs|PASS||frames>=15,enq>=18"
  "cbs|FAIL:TSN-C1|+FAULT=10"
  "cbs|FAIL:TSN-U1|+FAULT=12"
  "cbsgate|PASS||frames>=10,enq>=12"
  "cbsgate|FAIL:TSN-C1|+FAULT=10"
  "cbsgate|FAIL:TSN-C1|+FAULT=11"
  "psfp|PASS||frames>=10,enq>=16,psfp_frames>=16"
  "psfp|FAIL:TSN-F1|+FAULT=40"
  "psfp|FAIL:TSN-F2|+FAULT=41"
  "psfp|FAIL:TSN-F3|+FAULT=42"
  "psfp|FAIL:TSN-F4|+FAULT=43"
  "psfp|FAIL:TSN-F5|+FAULT=44"
  "psfp|FAIL:TSN-F6|+FAULT=45"
  "psfp|FAIL:TSN-F7|+FAULT=46"
  "psfp|FAIL:TSN-F8|+FAULT=47"
  "psfp|FAIL:TSN-BR1|+FAULT=48"
  "psfp|FAIL:TSN-BR2|+FAULT=49"
  "psfp|FAIL:TSN-F6|+FAULT=50"
  "talker|PASS||frames>=10,enq>=10,tk_frames>=10"
  "talker|FAIL:TSN-E1|+FAULT=51"
  "talker|FAIL:TSN-E2|+FAULT=52"
  "talker|FAIL:TSN-E3|+FAULT=53"
  "talker|FAIL:TSN-E4|+FAULT=54"
  "pre|PASS||frames>=12,enq>=12"
  "pre|FAIL:TSN-P1|+FAULT=60"
  "pre|FAIL:TSN-P2|+FAULT=61"
  "pre|FAIL:TSN-P3|+FAULT=62"
  "pre|FAIL:TSN-P4|+FAULT=63"
  "pre|FAIL:TSN-P5|+FAULT=64"
  "reconf|PASS||frames>=17,enq>=17,gate_obs>=5000"
  "reconf|FAIL:TSN-G10|+FAULT=70"
  "bmca|PASS||sync>=5,followup>=5,pdelay_req>=10,announce>=5,exchanges>=10,bmdec>=10,bmann>=5,bmto>=1,ten>=5,peer_announce>=11"
  "bmca|FAIL:TSN-A17|+FAULT=37"
  "bmca|FAIL:TSN-B1|+FAULT=38"
  "bmca|FAIL:TSN-B2|+FAULT=39"
  "bmca|FAIL:TSN-B3|+FAULT=40"
  "bmca|FAIL:TSN-B4|+FAULT=41"
  "bmca|FAIL:TSN-B5|+FAULT=42"
  "gptp|PASS||sync>=6,followup>=6,pdelay_req>=6,pdelay_resp>=6,resp_fu>=6,announce>=6,exchanges>=6,reports>=4,asc>=1"
  "gptp|FAIL:TSN-A1|+FAULT=20"
  "gptp|FAIL:TSN-A2|+FAULT=21"
  "gptp|FAIL:TSN-A3|+FAULT=22"
  "gptp|FAIL:TSN-A4|+FAULT=23"
  "gptp|FAIL:TSN-A5|+FAULT=24"
  "gptp|FAIL:TSN-A6|+FAULT=25"
  "gptp|FAIL:TSN-A7|+FAULT=26"
  "gptp|FAIL:TSN-A8|+FAULT=27"
  "gptp|FAIL:TSN-A9|+FAULT=28"
  "gptp|FAIL:TSN-A10|+FAULT=29"
  "gptp|FAIL:TSN-A11|+FAULT=30"
  "gptp|FAIL:TSN-A12|+FAULT=31"
  "gptp|FAIL:TSN-A13|+FAULT=32"
  "gptp|FAIL:TSN-A14|+FAULT=33"
  "gptp|FAIL:TSN-A15|+FAULT=34"
  "gptp|FAIL:TSN-A18|+FAULT=36"
  "gptpfar|PASS||pdelay_req>=6,exchanges>=6,reports>=4|sync=0 followup=0"
  "gptpfar|FAIL:TSN-A16|+FAULT=35"
)

# the gPTP benches take the seed through the link delay (columns), the peer's frequency error (ppm, either sign) and offset (ps): the same plusargs reach the reference stations and the monitor
seedargs() {
  [ -n "${SEED:-}" ] && [ "${SEED}" -gt 0 ] || return 0
  local sign=1 link
  [ $((SEED % 2)) = 0 ] && sign=-1
  case "$1" in
    gptpfar) link=$((150 + (SEED * 29) % 100)) ;;
    gptp|bmca) link=$((20 + (SEED * 37) % 90)) ;;
    *) return 0 ;;
  esac
  echo "+LINK=$link +PPM=$((sign * (5 + (SEED * 17) % 85))) +OFF=$((1000000 + SEED * 7919123))"
}

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

# judge <log> <expect> <need> <extra>: prints "match" or "MISMATCH (...)"
judge() {
  local log=$1 expect=$2 need=$3 extra=$4 res
  local rules pass fail dog
  rules=$(grep -m1 '^TSN RULES' "$log" | sed 's/^TSN RULES \[[^]]*\] *//')
  pass=$(grep -c -E '^TSN E2E PASS' "$log"); fail=$(grep -c -E '^TSN E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
  case "$expect" in
    PASS)
      if [ "$pass" = 1 ] && [ "$fail" = 0 ] && [ -z "$rules" ] && ! grep -q -E 'VIOLATION' "$log"; then
        res="match"
        for k in $(echo "$need" | tr ',' ' '); do
          min=1
          case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
          v=$(grep -m1 -E '^TSN E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
          if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
        done
        if [ "$res" = match ] && [ -n "$extra" ] && ! grep -q -E -e "$extra" "$log"; then res="MISMATCH (pattern '$extra' not in the log)"; fi
      else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
    FAIL:*)
      local ids
      ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' '\n' | LC_ALL=C sort | tr '\n' ' ' | sed 's/ $//')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  echo "$res"
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  IFS='|' read -r name tb args <<< "$c"
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($tb $args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/tsn/build.sh" "$tb" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  pids=(); logs=()
  flush() {
    local i
    for i in "${!pids[@]}"; do wait "${pids[$i]}" 2>/dev/null; done
    pids=()
  }
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need extra <<< "$r"
    [ "$rc" = "$name" ] || continue
    log="$OUT_ROOT/$name.s${SEED:-0}.$(echo "$pargs" | tr -c 'A-Za-z0-9=\n' '_').log"
    # shellcheck disable=SC2086
    ( taskset -c "$CPUS" prlimit --as=8589934592 -- timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs +TSN_QUIET ${SEED:+"+SEED=$SEED"} $(seedargs "$name") > "$log" 2>&1 ) &
    pids+=($!); logs+=("$log|$expect|$need|${extra:-}|$name $pargs")
    if [ ${#pids[@]} -ge "$JOBS" ]; then flush; fi
  done
  flush
  for e in "${logs[@]}"; do
    IFS='|' read -r log expect need extra label <<< "$e"
    res=$(judge "$log" "$expect" "$need" "$extra")
    echo "$label -> expect $expect: $res" | tee -a "$SUMMARY"
    case "$res" in match) n_ok=$((n_ok+1)) ;; *) n_bad=$((n_bad+1)) ;; esac
    grep -m2 -E '^TSN E2E (PASS|FAIL)' "$log" | sed 's/^/    /' | cut -c1-260 | tee -a "$SUMMARY"
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_ok" -gt 0 ] || { echo "no run executed (unknown config name or empty selection): failing" | tee -a "$SUMMARY" >&2; exit 1; }
[ "$n_bad" = 0 ]
