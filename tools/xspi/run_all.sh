#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every xSPI end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/xspi/run_all.sh [config-or-run-name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/flash-xspi/out), CPUS (default 1-7,17-23), RUN_TIMEOUT (per run, default 900 s),
#      SKIP_BUILD=1 (re-use the binaries of OUT_ROOT: give the SAME OUT_ROOT the build used), SHARD_K / SHARD_N, SEEDS (space list, adds
#      PASS runs of every config for those +XSPI_SEED values, used by sweep.sh), SEEDS_ONLY=1 (only those runs), TAG (summary file suffix)
# One build per CONFIG; the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "XSPI E2E PASS" line, no VIOLATION line, "XSPI VIOLATIONS: 0"
#   ONLY:<RULE>     "XSPI E2E FAIL", the checker reported <RULE> and no other rule (one defect, one rule: there is no way to allow a second one;
#                   a timeout or a hang is never a catch: the run must reach its final line)
#   FAILSB          "XSPI E2E FAIL" from the scoreboard (the controller compared the target's data against its mirror) and no violation
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/flash-xspi/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-7,17-23}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary${TAG:+.$TAG}.txt"
: > "$SUMMARY"

# name | build-time parameters
CONFIGS=(
  "p1_g0|-G DUT=0 -G SCRIPT=0 -G GRADE=0 -G N=8"
  "p1_g1|-G DUT=0 -G SCRIPT=0 -G GRADE=1 -G N=4"
  "p1_g2|-G DUT=0 -G SCRIPT=0 -G GRADE=2 -G N=4"
  "p1_g3|-G DUT=0 -G SCRIPT=0 -G GRADE=3 -G N=4"
  "x4_g0|-G DUT=0 -G SCRIPT=1 -G GRADE=0 -G N=6"
  "p2_g0|-G DUT=0 -G SCRIPT=2 -G GRADE=0 -G N=6"
  "p2_dbl|-G DUT=0 -G SCRIPT=2 -G GRADE=0 -G N=4 -G P2_DBL=1 -G LAT=12"
  "p2wl|-G DUT=0 -G SCRIPT=4 -G GRADE=0 -G N=6 -G P2_WLAT=1 -G LAT=6"
  "p2wl_dbl|-G DUT=0 -G SCRIPT=4 -G GRADE=0 -G N=4 -G P2_WLAT=1 -G P2_DBL=1 -G LAT=12"
  "svt_g0|-G DUT=1 -G SCRIPT=3 -G GRADE=0 -G N=8"
  "svt_g2|-G DUT=1 -G SCRIPT=3 -G GRADE=2 -G N=4"
  "svc_g0|-G DUT=2 -G GRADE=0"
  "svc_g3|-G DUT=2 -G GRADE=3"
)

# config | expect | plusargs
RUNS=(
  "p1_g0|PASS|"
  "p1_g1|PASS|"
  "p1_g2|PASS|"
  "p1_g3|PASS|"
  "x4_g0|PASS|"
  "p2_g0|PASS|"
  "p2_dbl|PASS|"
  "p2wl|PASS|"
  "p2wl_dbl|PASS|"
  "svt_g0|PASS|"
  "svt_g2|PASS|"
  "svc_g0|PASS|"
  "svc_g3|PASS|"
  "p1_g0|ONLY:XSPI-D1|+XSPI_FAULT=setup"
  "p1_g0|ONLY:XSPI-D2|+XSPI_FAULT=hold"
  "p1_g0|ONLY:XSPI-K1|+XSPI_FAULT=period"
  "p1_g0|ONLY:XSPI-S2|+XSPI_FAULT=csl_ckh"
  "p1_g0|ONLY:XSPI-S3|+XSPI_FAULT=ckl_csh"
  "p1_g0|ONLY:XSPI-P1|+XSPI_FAULT=ext"
  "p1_g0|ONLY:XSPI-P4|+XSPI_FAULT=nowren"
  "p1_g0|ONLY:XSPI-P3|+XSPI_FAULT=addrlsb"
  "p1_g0|ONLY:XSPI-O1|+XSPI_DEV_FAULT=rq"
  "p1_g0|ONLY:XSPI-O2|+XSPI_DEV_FAULT=rqh"
  "p1_g0|ONLY:XSPI-S6|+XSPI_DEV_FAULT=ds_hiz"
  "p1_g0|ONLY:XSPI-S7|+XSPI_DEV_FAULT=ds_redrive"
  "p1_g2|ONLY:XSPI-D1|+XSPI_FAULT=setup"
  "p1_g3|ONLY:XSPI-K1|+XSPI_FAULT=period"
  "svt_g0|FAILSB|+FAULT=1"
  "svt_g0|FAILSB|+FAULT=2"
  "svt_g0|FAILSB|+FAULT=3"
  "svc_g0|ONLY:XSPI-D2|+FAULT=1"
  "svc_g0|ONLY:XSPI-P1|+FAULT=2"
  "svc_g0|ONLY:XSPI-S2|+FAULT=3"
  "svc_g0|ONLY:XSPI-S3|+FAULT=4"
)
[ -n "${SEEDS_ONLY:-}" ] && RUNS=()
for sd in ${SEEDS:-}; do
  for c in "${CONFIGS[@]}"; do
    n=${c%%|*}
    case "$n" in svc_*) continue ;; esac
    RUNS+=("$n|PASS|+XSPI_SEED=$sd")
  done
done

declare -A BUILT
rc=0
FILTER=("$@")
want() {
  if [ "${#FILTER[@]}" -eq 0 ]; then return 0; fi
  for f in "${FILTER[@]}"; do if [ "$f" = "$1" ] || [ "$f" = "$2" ]; then return 0; fi; done
  return 1
}

build() {
  local name=$1
  [ -n "${BUILT[$name]:-}" ] && return "${BUILT[$name]}"
  if [ -n "${SKIP_BUILD:-}" ]; then
    if [ -x "$OUT_ROOT/$name/obj/Vtb" ]; then BUILT[$name]=0; else echo "NO BINARY $OUT_ROOT/$name/obj/Vtb (SKIP_BUILD needs the OUT_ROOT of the build)" | tee -a "$SUMMARY"; BUILT[$name]=1; fi
    return "${BUILT[$name]}"
  fi
  local c opts
  for c in "${CONFIGS[@]}"; do
    [ "${c%%|*}" = "$name" ] && opts=${c#*|}
  done
  # shellcheck disable=SC2086
  if CPUS=$CPUS "$HERE/tools/xspi/build.sh" "$name" "$OUT_ROOT/$name" $opts > "$OUT_ROOT/$name.build.log" 2>&1; then
    BUILT[$name]=0
  else
    echo "BUILD FAILED  $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"
    BUILT[$name]=1
  fi
  return "${BUILT[$name]}"
}

i=0
nruns=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  tag="$name.$i"
  want "$name" "$tag" || continue
  if [ -n "${SHARD_N:-}" ] && [ $((i % SHARD_N)) -ne "${SHARD_K:-0}" ]; then continue; fi
  if ! build "$name"; then rc=1; continue; fi
  log="$OUT_ROOT/$tag.run.log"
  # shellcheck disable=SC2086
  (cd "$OUT_ROOT/$name" && taskset -c "$CPUS" timeout "$RUN_TIMEOUT" prlimit --as=$((16 * 1024 * 1024 * 1024)) -- ./obj/Vtb $args) > "$log" 2>&1
  nruns=$((nruns + 1))
  case "$expect" in
    PASS)
      if grep -q "^XSPI E2E PASS$" "$log" && ! grep -q "VIOLATION \[\|E2E FAIL" "$log" && grep -q "^XSPI VIOLATIONS: 0$" "$log"; then
        echo "ok   $tag [$args]: $(grep -m1 'E2E PASS \[' "$log" | cut -c1-110)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: expected PASS (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    FAILSB)
      if grep -q "XSPI E2E FAIL" "$log" && ! grep -q "VIOLATION \[" "$log" && ! grep -q "^XSPI E2E PASS$" "$log"; then
        echo "ok   $tag [$args]: scoreboard caught it: $(grep -m1 'E2E FAIL \[' "$log" | cut -c1-120)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: the scoreboard mismatch did not appear alone (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    ONLY:*)
      rule=${expect#ONLY:}
      case "$rule" in *:*|*,*|*" "*) echo "FAIL $tag [$args]: malformed expectation '$expect' (ONLY:<RULE> takes one rule)" | tee -a "$SUMMARY"; rc=1; continue ;; esac
      seen=$(grep -o "VIOLATION \[[^]]*\] XSPI-[A-Z0-9]*" "$log" | awk '{print $NF}' | sort -u | tr '\n' ' ')
      extra=""
      for x in $seen; do [ "$x" = "$rule" ] || extra="$extra $x"; done
      if grep -q "XSPI E2E FAIL" "$log" && ! grep -q "^XSPI E2E PASS$" "$log" && grep -q "VIOLATION \[[^]]*\] $rule " "$log" && [ -z "$extra" ]; then
        echo "ok   $tag [$args]: only $rule caught: $(grep -m1 "VIOLATION \[[^]]*\] $rule " "$log" | cut -c1-120)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: want only $rule, saw [$seen] (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
  esac
done
echo "RUNS: $nruns" | tee -a "$SUMMARY"
[ "$nruns" -gt 0 ] || { echo "no run executed" | tee -a "$SUMMARY"; rc=1; }
exit $rc
