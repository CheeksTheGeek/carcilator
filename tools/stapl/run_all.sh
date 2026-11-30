#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every Jam player end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/stapl/run_all.sh [config-or-run-name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/stapl/out), CPUS (cores the builds use, default 1-2), RUN_CPUS (space separated cores,
#      one run per core at a time, default "3 4 5 6"), RUN_TIMEOUT (per run, default 200 s)
# Outcomes:
#   PASS            "JAM E2E PASS", no "JTAG VIOLATION" line
#   PASSEXIT        as PASS (the run passes +JAM_EXPECT=1: the program is supposed to detect a defect and EXIT 1), and a PRINT line proves it
#   FAIL:<RULE-ID>  "JAM E2E FAIL", at least one "VIOLATION [..] <RULE-ID>" line and no violation of another rule (an RTL fault caught by exactly
#                   its rule of the JTAG pin checker); FAIL:<RULE-ID>+<RULE-ID>... also allows the listed consequence rules
#   FAILSB          "JAM PLAYER FAIL" with "exited with": the Jam program's own COMPARE / counting caught the RTL fault (a scoreboard)
# A timeout or an unrelated failure never counts as a catch.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/stapl/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-200}
RUN_CPUS=(${RUN_CPUS:-3 4 5 6})
JAM=$HERE/rtl/stapl_ref/jam
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters
CONFIGS=(
  "single|-G DEVICES=1"
  "chain|-G DEVICES=2"
)

# config | expect | plusargs
RUNS=(
  "single|PASS|+JAM_FILE=$JAM/idcode.jam"
  "single|PASS|+JAM_FILE=$JAM/user.jam"
  "single|PASS|+JAM_FILE=$JAM/bypass.jam"
  "single|PASS|+JAM_FILE=$JAM/program.jam"
  "single|PASS|+JAM_FILE=$JAM/program.jam +JAM_INIT=DO_VERIFY=0"
  "single|PASSEXIT|+JAM_FILE=$JAM/program.jam +JAM_INIT=DO_PROGRAM=0 +JAM_EXPECT=1"
  "chain|PASS|+JAM_FILE=$JAM/chain2.jam"
  "single|FAILSB|+JAM_FILE=$JAM/idcode.jam +FAULT=1"
  "single|FAIL:JTAG-T6+JTAG-S1+JTAG-S2|+JAM_FILE=$JAM/idcode.jam +FAULT=2"
  "single|FAIL:JTAG-S1|+JAM_FILE=$JAM/idcode.jam +FAULT=3"
  "single|FAIL:JTAG-S3|+JAM_FILE=$JAM/bypass.jam +FAULT=4"
  "single|FAIL:JTAG-S2|+JAM_FILE=$JAM/idcode.jam +FAULT=5"
)

FILTER=("$@")
want() {
  [ "${#FILTER[@]}" -eq 0 ] && return 0
  for f in "${FILTER[@]}"; do [ "$f" = "$1" ] || [ "$f" = "$2" ] && return 0; done
  return 1
}

declare -A BUILT
i=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  want "$name" "$name.$i" || continue
  [ -n "${BUILT[$name]:-}" ] && continue
  opts=""
  for c in "${CONFIGS[@]}"; do IFS='|' read -r n o <<< "$c"; [ "$n" = "$name" ] && opts=$o; done
  # shellcheck disable=SC2086
  if CARCILATOR_TARGET_DIR="${STAPL_TARGET_ROOT:-/mnt/bulk/carc-target}/stapl-$name" "$HERE/tools/stapl/build.sh" "$name" "$OUT_ROOT/$name" $opts > "$OUT_ROOT/$name.build.log" 2>&1; then
    BUILT[$name]=0
  else
    echo "BUILD FAILED  $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"
    BUILT[$name]=1
  fi
done

i=0
slot=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  want "$name" "$name.$i" || continue
  [ "${BUILT[$name]:-1}" = 0 ] || continue
  cpu=${RUN_CPUS[$((slot % ${#RUN_CPUS[@]}))]}
  slot=$((slot + 1))
  # shellcheck disable=SC2086
  (cd "$OUT_ROOT/$name" && taskset -c "$cpu" timeout "$RUN_TIMEOUT" ./obj/Vtb $args > "$OUT_ROOT/$name.$i.run.log" 2>&1) &
  if [ $((slot % ${#RUN_CPUS[@]})) = 0 ]; then wait; fi
done
wait

rc=0
i=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  tag="$name.$i"
  want "$name" "$tag" || continue
  log="$OUT_ROOT/$tag.run.log"
  short=${args//$JAM\//}
  if [ ! -f "$log" ]; then echo "FAIL $tag [$short]: no run log (build failed)" | tee -a "$SUMMARY"; rc=1; continue; fi
  case "$expect" in
    PASS|PASSEXIT)
      if grep -q "JAM E2E PASS$" "$log" && ! grep -q "VIOLATION \[\|E2E FAIL" "$log" && { [ "$expect" = PASS ] || grep -q "JAM PRINT: errors: 1" "$log"; }; then
        echo "ok   $tag [$short]: $(grep -m1 'PLAYER PASS' "$log" | cut -c1-110)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$short]: expected $expect (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    FAILSB)
      if grep -q "JAM PLAYER FAIL .*exited with" "$log" && grep -q "JAM E2E FAIL" "$log" && ! grep -q "JAM E2E PASS$" "$log" && ! grep -q "VIOLATION \[" "$log"; then
        echo "ok   $tag [$short]: the program's own verification caught it: $(grep -m1 'PLAYER FAIL' "$log" | cut -c1-100)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$short]: the program did not detect the defect (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    FAIL:*)
      # FAIL:<RULE> or FAIL:<RULE>+<CONSEQUENCE>+...: the primary rule must be reported and no rule outside the list (a TDO that changes on the rising
      # edge also moves the enable edge and the captured bits, so the checker reports S1 / S2 besides T6)
      allowed=${expect#FAIL:}
      rule=${allowed%%+*}
      others=$(grep -o "VIOLATION \[[^]]*\] JTAG-[A-Z0-9]*" "$log" | awk '{print $3}' | sort -u | grep -v -x -F "$(tr '+' '\n' <<< "$allowed")" | tr '\n' ' ')
      if grep -q "JAM E2E FAIL" "$log" && grep -q "VIOLATION \[[^]]*\] $rule " "$log" && ! grep -q "JAM E2E PASS$" "$log" && [ -z "$others" ]; then
        echo "ok   $tag [$short]: $rule caught: $(grep -m1 "VIOLATION \[[^]]*\] $rule " "$log" | cut -c1-120)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$short]: $rule was not reported alone (other rules: ${others:-none}; see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
  esac
done
exit $rc
