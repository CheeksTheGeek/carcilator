#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every RISC-V debug end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/riscv-debug/run_all.sh [config-or-run-name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/rvdbg/out), CPUS (cores the builds use, default 1-2), RUN_CPUS (space separated cores the
#      runs use, one run per core at a time, default "3 4 5 6"), RUN_TIMEOUT (per run, default 200 s)
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs (the script and the RTL
# fault are plusargs, so a fault run needs no rebuild). Outcomes:
#   PASS            the final "RVDBG E2E PASS" line, no VIOLATION line and no "E2E FAIL"
#   FAIL:<RULE-ID>  "RVDBG E2E FAIL", at least one "VIOLATION [..] <RULE-ID>" line and NO violation of any other rule: the injected defect (an RTL
#                   fault or a defective debugger script) was caught by exactly its rule
# "FAIL and no PASS" alone is never enough for a fault run: a timeout or an unrelated failure must not count as a catch.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/rvdbg/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-200}
RUN_CPUS=(${RUN_CPUS:-3 4 5 6})
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters
CONFIGS=(
  "full|"
  "slow|-G CMD_LAT=3000 -G SB_LAT=3000"
  "dtmbusy|-G DMI_LAT=25 -G DTM_IDLE=7"
  "auth|-G AUTH_KEY=305419896"
  "pb1|-G PBS=1 -G CMD_LIMIT_PS=50000000"
)

# config | expect | plusargs
RUNS=(
  "full|PASS|"
  "full|PASS|+RV_SCRIPT=basic"
  "full|PASS|+RV_SCRIPT=errors"
  "full|PASS|+RV_SCRIPT=run"
  "full|PASS|+RV_SCRIPT=harts"
  "full|PASS|+RV_SCRIPT=registers"
  "full|PASS|+RV_SCRIPT=dtm"
  "full|PASS|+RV_SCRIPT=bypass"
  "slow|PASS|+RV_SCRIPT=busy"
  "full|FAIL:RVD-D1|+DTM_FAULT=1 +RV_SCRIPT=dtm"
  "full|FAIL:RVD-D2|+DTM_FAULT=2 +RV_SCRIPT=dtm"
  "full|FAIL:RVD-D3|+DTM_FAULT=3 +RV_SCRIPT=dtm"
  "full|FAIL:RVD-D13|+DTM_FAULT=4"
  "full|FAIL:RVD-D14|+DTM_FAULT=5"
  "full|FAIL:RVD-D4|+DTM_FAULT=6 +RV_SCRIPT=dtm"
  "full|FAIL:RVD-R1|+FAULT=1"
  "full|FAIL:RVD-R3|+FAULT=2 +RV_SCRIPT=r3"
  "full|FAIL:RVD-C1|+FAULT=3"
  "full|FAIL:RVD-C2|+FAULT=4"
  "full|FAIL:RVD-C3|+FAULT=5"
  "full|FAIL:RVD-C4|+FAULT=6"
  "full|FAIL:RVD-A1|+FAULT=7 +RV_SCRIPT=a1"
  "full|FAIL:RVD-A4|+FAULT=8"
  "full|FAIL:RVD-A7|+FAULT=9 +RV_SCRIPT=a7"
  "full|FAIL:RVD-S5|+FAULT=10"
  "full|FAIL:RVD-S9|+FAULT=11"
  "full|FAIL:RVD-R4|+FAULT=12"
  "full|FAIL:RVD-M13|+FAULT=13"
  "full|FAIL:RVD-M1|+FAULT=14"
  "full|FAIL:RVD-A10|+FAULT=15"
  "full|FAIL:RVD-M4|+FAULT=16"
  "full|FAIL:RVD-S6|+FAULT=17"
  "full|FAIL:RVD-S3|+FAULT=18"
  "full|FAIL:RVD-R5|+FAULT=19"
  "full|FAIL:RVD-M10|+FAULT=20"
  "full|FAIL:RVD-M11|+FAULT=21"
  "full|FAIL:RVD-C5|+FAULT=22"
  "full|FAIL:RVD-R6|+FAULT=23 +RV_SCRIPT=r6"
  "full|FAIL:RVD-R2|+FAULT=24"
  "full|FAIL:RVD-S7|+FAULT=25"
  "full|FAIL:RVD-S8|+FAULT=26"
  "full|FAIL:RVD-M8|+FAULT=27"
  "full|FAIL:RVD-H1|+RV_SCRIPT=h1"
  "full|FAIL:RVD-H2|+RV_SCRIPT=h2"
  "slow|FAIL:RVD-H3|+RV_SCRIPT=h3"
  "full|FAIL:RVD-H4|+RV_SCRIPT=h4"
  # the rules that first had only Rust negatives: each one-step script is clean on the correct DM / DTM and trips only its rule with the fault
  "full|PASS|+RV_SCRIPT=d6"
  "full|FAIL:RVD-D6|+DTM_FAULT=8 +RV_SCRIPT=d6"
  "full|PASS|+RV_SCRIPT=d7"
  "full|FAIL:RVD-D7|+DTM_FAULT=9 +RV_SCRIPT=d7"
  "full|FAIL:RVD-D11|+DTM_FAULT=13 +RV_SCRIPT=bypass"
  "full|FAIL:RVD-D12|+RV_SCRIPT=d12"
  "dtmbusy|PASS|+RV_SCRIPT=basic"
  "dtmbusy|PASS|+RV_SCRIPT=d5"
  "dtmbusy|FAIL:RVD-D5|+DTM_FAULT=7 +RV_SCRIPT=d5"
  "dtmbusy|PASS|+RV_SCRIPT=d8"
  "dtmbusy|FAIL:RVD-D8|+DTM_FAULT=10 +RV_SCRIPT=d8"
  "dtmbusy|PASS|+RV_SCRIPT=d9"
  "dtmbusy|FAIL:RVD-D9|+DTM_FAULT=11 +RV_SCRIPT=d9"
  "dtmbusy|PASS|+RV_SCRIPT=d10"
  "dtmbusy|FAIL:RVD-D10|+DTM_FAULT=12 +RV_SCRIPT=d10"
  "full|PASS|+RV_SCRIPT=m2"
  "full|FAIL:RVD-M2|+FAULT=37 +RV_SCRIPT=m2"
  "full|PASS|+RV_SCRIPT=pre"
  "full|FAIL:RVD-M3|+FAULT=38 +RV_SCRIPT=pre"
  "full|PASS|+RV_SCRIPT=m5"
  "full|FAIL:RVD-M5|+FAULT=39 +RV_SCRIPT=m5"
  "pb1|PASS|+RV_SCRIPT=m6"
  "pb1|PASS|+RV_SCRIPT=progbuf"
  "pb1|FAIL:RVD-M6|+FAULT=40 +RV_SCRIPT=m6"
  "auth|PASS|+RV_SCRIPT=locked"
  "auth|FAIL:RVD-M7|+FAULT=41 +RV_SCRIPT=m7"
  "full|PASS|+RV_SCRIPT=m9"
  "full|FAIL:RVD-M9|+FAULT=42 +RV_SCRIPT=m9"
  "full|PASS|+RV_SCRIPT=m12"
  "full|FAIL:RVD-M12|+FAULT=43 +RV_SCRIPT=m12"
  "full|PASS|+RV_SCRIPT=a2"
  "full|FAIL:RVD-A2|+FAULT=28 +RV_SCRIPT=a2"
  "slow|PASS|+RV_SCRIPT=a3"
  "slow|FAIL:RVD-A3|+FAULT=29 +RV_SCRIPT=a3"
  "full|PASS|+RV_SCRIPT=a5"
  "full|FAIL:RVD-A5|+FAULT=30 +RV_SCRIPT=a5"
  "full|PASS|+RV_SCRIPT=a6"
  "full|FAIL:RVD-A6|+FAULT=31 +RV_SCRIPT=a6"
  "pb1|PASS|+RV_SCRIPT=a8"
  "pb1|FAIL:RVD-A8|+FAULT=32 +RV_SCRIPT=a8"
  "full|PASS|+RV_SCRIPT=a9"
  "full|FAIL:RVD-A9|+FAULT=33 +RV_SCRIPT=a9"
  "full|PASS|+RV_SCRIPT=s1"
  "full|FAIL:RVD-S1|+FAULT=34 +RV_SCRIPT=s1"
  "slow|PASS|+RV_SCRIPT=s2"
  "slow|FAIL:RVD-S2|+FAULT=35 +RV_SCRIPT=s2"
  "full|PASS|+RV_SCRIPT=s4"
  "full|FAIL:RVD-S4|+FAULT=36 +RV_SCRIPT=s4"
)

FILTER=("$@")
want() {
  [ "${#FILTER[@]}" -eq 0 ] && return 0
  for f in "${FILTER[@]}"; do [ "$f" = "$1" ] || [ "$f" = "$2" ] && return 0; done
  return 1
}

# builds (sequential): only the configs a selected run needs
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
  if CARCILATOR_TARGET_DIR="${RVDBG_TARGET_ROOT:-/mnt/bulk/carc-target}/rvdbg-$name" "$HERE/tools/riscv-debug/build.sh" "$name" "$OUT_ROOT/$name" $opts > "$OUT_ROOT/$name.build.log" 2>&1; then
    BUILT[$name]=0
  else
    echo "BUILD FAILED  $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"
    BUILT[$name]=1
  fi
done

# runs, one per core, in parallel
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

# verdicts
rc=0
i=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  tag="$name.$i"
  want "$name" "$tag" || continue
  log="$OUT_ROOT/$tag.run.log"
  if [ ! -f "$log" ]; then echo "FAIL $tag [$args]: no run log (build failed)" | tee -a "$SUMMARY"; rc=1; continue; fi
  case "$expect" in
    PASS)
      if grep -q "RVDBG E2E PASS$" "$log" && ! grep -q "VIOLATION \[\|E2E FAIL" "$log"; then
        echo "ok   $tag [$args]: $(grep -m1 'E2E PASS \[' "$log" | cut -c1-120)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: expected PASS (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    FAIL:*)
      rule=${expect#FAIL:}
      others=$(grep -o "VIOLATION \[[^]]*\] RVD-[A-Z0-9]*" "$log" | awk '{print $3}' | sort -u | grep -v -x "$rule" | tr '\n' ' ')
      if grep -q "RVDBG E2E FAIL" "$log" && grep -q "VIOLATION \[[^]]*\] $rule " "$log" && ! grep -q "RVDBG E2E PASS$" "$log" && [ -z "$others" ]; then
        echo "ok   $tag [$args]: $rule caught: $(grep -m1 "VIOLATION \[[^]]*\] $rule " "$log" | cut -c1-140)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: $rule was not reported alone (other rules: ${others:-none}; see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
  esac
done
exit $rc
