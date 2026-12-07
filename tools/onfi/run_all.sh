#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every ONFI end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/onfi/run_all.sh [config-or-run-name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/flash-onfi/out), CPUS (default 8-9), RUN_TIMEOUT (per run, default 600 s),
#      SHARD_K / SHARD_N (run only every SHARD_N-th run; shards need their own OUT_ROOT and ONFI_TARGET_PFX), SKIP_BUILD=1 (reuse
#      the binaries; give the SAME OUT_ROOT the build used), SEEDS="1 2 .." (adds +ONFI_SEED=<s> to every PASS run: the sweep)
# One build per CONFIG (build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            "ONFI E2E PASS" and no VIOLATION line
#   ONLY:<RULE-ID>  "ONFI E2E FAIL", a "VIOLATION [..] <RULE-ID>" line, and NO other rule id (a timeout never counts as a catch)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/flash-onfi/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
CPUS=${CPUS:-8-9}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters
CONFIGS=(
  "sdr_m0|-G MODE=0 -G N=4"
  "sdr_m1|-G MODE=1 -G N=4"
  "sdr_m2|-G MODE=2 -G N=4"
  "sdr_m3|-G MODE=3 -G N=4"
  "sdr_m4|-G MODE=4 -G N=4"
  "sdr_m5|-G MODE=5 -G N=4"
  "nv_m0|-G IFACE=1 -G MODE=0 -G N=3"
  "nv_m1|-G IFACE=1 -G MODE=1 -G N=3"
  "nv_m2|-G IFACE=1 -G MODE=2 -G N=3"
  "nv_m3|-G IFACE=1 -G MODE=3 -G N=3"
  "nv_m4|-G IFACE=1 -G MODE=4 -G N=3"
  "nv_m5|-G IFACE=1 -G MODE=5 -G N=3"
  "nv_m2p|-G IFACE=1 -G MODE=2 -G N=3 -G NV_PER=24999"
  "ddr2_m0|-G IFACE=2 -G MODE=0 -G N=3"
  "ddr2_m1|-G IFACE=2 -G MODE=1 -G N=3"
  "ddr2_m2|-G IFACE=2 -G MODE=2 -G N=3"
  "ddr2_m3|-G IFACE=2 -G MODE=3 -G N=3"
  "ddr2_m4|-G IFACE=2 -G MODE=4 -G N=3"
  "ddr2_m5|-G IFACE=2 -G MODE=5 -G N=3"
  "ddr2_m6|-G IFACE=2 -G MODE=6 -G N=3 -G WAKE_HALF=250"
  "ddr2_m7|-G IFACE=2 -G MODE=7 -G N=3 -G WAKE_HALF=250"
  "ddr2_m8|-G IFACE=2 -G MODE=8 -G N=3 -G WAKE_HALF=250"
  "ddr2_m9|-G IFACE=2 -G MODE=9 -G N=3 -G WAKE_HALF=250"
  "ddr2_m10|-G IFACE=2 -G MODE=10 -G N=3 -G WAKE_HALF=250"
  "ddr3_m0|-G IFACE=3 -G MODE=0 -G N=3"
  "ddr3_m1|-G IFACE=3 -G MODE=1 -G N=3"
  "ddr3_m2|-G IFACE=3 -G MODE=2 -G N=3"
  "ddr3_m3|-G IFACE=3 -G MODE=3 -G N=3"
  "ddr3_m4|-G IFACE=3 -G MODE=4 -G N=3"
  "ddr3_m5|-G IFACE=3 -G MODE=5 -G N=3"
  "ddr3_m6|-G IFACE=3 -G MODE=6 -G N=3 -G WAKE_HALF=250"
  "ddr3_m7|-G IFACE=3 -G MODE=7 -G N=3 -G WAKE_HALF=250"
  "ddr3_m8|-G IFACE=3 -G MODE=8 -G N=3 -G WAKE_HALF=250"
  "ddr3_m9|-G IFACE=3 -G MODE=9 -G N=3 -G WAKE_HALF=250"
  "ddr3_m10|-G IFACE=3 -G MODE=10 -G N=3 -G WAKE_HALF=250"
  "ddr3_m13|-G IFACE=3 -G MODE=13 -G N=3 -G WAKE_HALF=250"
  "ddr3_m14|-G IFACE=3 -G MODE=14 -G N=3 -G WAKE_HALF=250"
  "ddr3_m15|-G IFACE=3 -G MODE=15 -G N=3 -G WAKE_HALF=250"
  "ddr3_m16|-G IFACE=3 -G MODE=16 -G N=3 -G WAKE_HALF=250"
  "ddr3_m17|-G IFACE=3 -G MODE=17 -G N=3 -G WAKE_HALF=250"
  "ddr3_m18|-G IFACE=3 -G MODE=18 -G N=3 -G WAKE_HALF=250 -G WAKE_FAST=10"
  "ddr3_m19|-G IFACE=3 -G MODE=19 -G N=3 -G WAKE_HALF=250 -G WAKE_FAST=10"
  "ddr3_m20|-G IFACE=3 -G MODE=20 -G N=3 -G WAKE_HALF=250 -G WAKE_FAST=10"
  "ddr3_m21|-G IFACE=3 -G MODE=21 -G N=3 -G WAKE_HALF=250 -G WAKE_FAST=10"
  "ddr3_m22|-G IFACE=3 -G MODE=22 -G N=3 -G WAKE_HALF=250 -G WAKE_FAST=10"
  "ddr3_m11|-G IFACE=3 -G MODE=11 -G N=3 -G WAKE_HALF=250"
  "ddr3_m12|-G IFACE=3 -G MODE=12 -G N=3 -G WAKE_HALF=250"
)

# config | expect | plusargs
RUNS=(
  "sdr_m0|PASS|"
  "sdr_m1|PASS|"
  "sdr_m2|PASS|"
  "sdr_m3|PASS|"
  "sdr_m4|PASS|"
  "sdr_m5|PASS|"
  "sdr_m0|ONLY:ONFI-S5|+FAULT=1"
  "sdr_m0|ONLY:ONFI-S6|+FAULT=2"
  "sdr_m0|ONLY:ONFI-S7|+FAULT=3"
  "sdr_m0|ONLY:ONFI-S1|+FAULT=4"
  "sdr_m0|ONLY:ONFI-S3|+FAULT=5"
  "sdr_m0|ONLY:ONFI-S2|+FAULT=6"
  "sdr_m0|ONLY:ONFI-S4|+FAULT=7"
  "sdr_m0|ONLY:ONFI-S8|+FAULT=8"
  "sdr_m0|ONLY:ONFI-S9|+FAULT=9"
  "sdr_m0|ONLY:ONFI-C6|+FAULT=10"
  "sdr_m0|ONLY:ONFI-C4|+FAULT=11"
  "sdr_m0|ONLY:ONFI-C5|+FAULT=12"
  "sdr_m0|ONLY:ONFI-S10|+FAULT=13"
  "sdr_m0|ONLY:ONFI-S11|+FAULT=14"
  "sdr_m0|ONLY:ONFI-S12|+FAULT=15"
  "sdr_m0|ONLY:ONFI-C8|+FAULT=16"
  "sdr_m0|ONLY:ONFI-C10|+FAULT=17"
  "sdr_m0|ONLY:ONFI-C11|+FAULT=18"
  "sdr_m0|ONLY:ONFI-C7|+FAULT=19"
  "sdr_m0|ONLY:ONFI-C2|+FAULT=20"
  "sdr_m0|ONLY:ONFI-C3|+FAULT=21"
  "sdr_m3|ONLY:ONFI-C13|+FAULT=22"
  "sdr_m0|ONLY:ONFI-C1|+FAULT=23"
  "sdr_m0|ONLY:ONFI-C9|+FAULT=24"
  "sdr_m3|ONLY:ONFI-S5|+FAULT=1"
  "sdr_m3|ONLY:ONFI-S8|+FAULT=8"
  "sdr_m3|ONLY:ONFI-S11|+FAULT=14"
  "sdr_m5|ONLY:ONFI-S5|+FAULT=1"
  "sdr_m5|ONLY:ONFI-S12|+FAULT=15"
  "sdr_m0|ONLY:ONFI-V1|+ONFI_DEV_FAULT=twb"
  "sdr_m0|ONLY:ONFI-V2|+ONFI_DEV_FAULT=tfeat"
  "sdr_m0|ONLY:ONFI-V4|+ONFI_DEV_FAULT=trea"
  "sdr_m0|ONLY:ONFI-V5|+ONFI_DEV_FAULT=trhz"
  "sdr_m0|ONLY:ONFI-V6|+ONFI_DEV_FAULT=tchz"
  "sdr_m5|ONLY:ONFI-V7|+ONFI_DEV_FAULT=trloh"
  "nv_m0|PASS|"
  "nv_m1|PASS|"
  "nv_m2|PASS|"
  "nv_m3|PASS|"
  "nv_m4|PASS|"
  "nv_m5|PASS|"
  "nv_m2p|PASS|"
  "ddr2_m0|PASS|"
  "ddr2_m1|PASS|"
  "ddr2_m2|PASS|"
  "ddr2_m3|PASS|"
  "ddr2_m4|PASS|"
  "ddr2_m5|PASS|"
  "ddr2_m6|PASS|"
  "ddr2_m7|PASS|"
  "ddr2_m8|PASS|"
  "ddr2_m9|PASS|"
  "ddr2_m10|PASS|"
  "ddr3_m0|PASS|"
  "ddr3_m1|PASS|"
  "ddr3_m2|PASS|"
  "ddr3_m3|PASS|"
  "ddr3_m4|PASS|"
  "ddr3_m5|PASS|"
  "ddr3_m6|PASS|"
  "ddr3_m7|PASS|"
  "ddr3_m8|PASS|"
  "ddr3_m9|PASS|"
  "ddr3_m10|PASS|"
  "ddr3_m13|PASS|"
  "ddr3_m14|PASS|"
  "ddr3_m15|PASS|"
  "ddr3_m16|PASS|"
  "ddr3_m17|PASS|"
  "ddr3_m18|PASS|"
  "ddr3_m19|PASS|"
  "ddr3_m20|PASS|"
  "ddr3_m21|PASS|"
  "ddr3_m22|PASS|"
  "ddr3_m11|PASS|"
  "ddr3_m12|PASS|"
  "nv_m3|ONLY:ONFI-N1|+FAULT=40"
  "nv_m3|ONLY:ONFI-N2|+FAULT=41"
  "nv_m3|ONLY:ONFI-N3|+FAULT=42"
  "nv_m3|ONLY:ONFI-N4|+FAULT=43"
  "nv_m3|ONLY:ONFI-N5|+FAULT=44"
  "nv_m2p|ONLY:ONFI-N6|+FAULT=45"
  "nv_m3|ONLY:ONFI-N7|+FAULT=46"
  "nv_m3|ONLY:ONFI-N8|+FAULT=47"
  "nv_m3|ONLY:ONFI-N9|+FAULT=48"
  "nv_m3|ONLY:ONFI-N10|+FAULT=49"
  "nv_m3|ONLY:ONFI-N11|+FAULT=50"
  "nv_m3|ONLY:ONFI-N12|+FAULT=51"
  "nv_m3|ONLY:ONFI-V10|+ONFI_DEV_FAULT=tdqsck"
  "nv_m3|ONLY:ONFI-V11|+ONFI_DEV_FAULT=tdqsq"
  "nv_m3|ONLY:ONFI-V12|+ONFI_DEV_FAULT=tqh"
  "nv_m3|ONLY:ONFI-V13|+ONFI_DEV_FAULT=tdqshz"
  "nv_m0|ONLY:ONFI-N7|+FAULT=46"
  "nv_m5|ONLY:ONFI-N9|+FAULT=48"
  "nv_m5|ONLY:ONFI-N11|+FAULT=50"
  "ddr2_m3|ONLY:ONFI-D1|+FAULT=52"
  "ddr2_m0|ONLY:ONFI-D1|+FAULT=52"
  "ddr2_m3|ONLY:ONFI-D2|+FAULT=30"
  "ddr2_m3|ONLY:ONFI-D3|+FAULT=31"
  "ddr2_m3|ONLY:ONFI-D4|+FAULT=32"
  "ddr2_m3|ONLY:ONFI-D5|+FAULT=33"
  "ddr2_m3|ONLY:ONFI-D6|+FAULT=34"
  "ddr2_m3|ONLY:ONFI-D7|+FAULT=35"
  "ddr2_m3|ONLY:ONFI-D8|+FAULT=36"
  "ddr2_m3|ONLY:ONFI-D9|+FAULT=37"
  "ddr2_m3|ONLY:ONFI-V8|+ONFI_DEV_FAULT=tdqsd"
  "ddr2_m3|ONLY:ONFI-V9|+ONFI_DEV_FAULT=tdqsre"
  "ddr2_m0|ONLY:ONFI-D2|+FAULT=30"
  "ddr2_m5|ONLY:ONFI-D4|+FAULT=32"
  "ddr2_m0|ONLY:ONFI-V8|+ONFI_DEV_FAULT=tdqsd"
  "ddr3_m0|ONLY:ONFI-D6|+FAULT=34"
  "ddr3_m0|ONLY:ONFI-V9|+ONFI_DEV_FAULT=tdqsre"
  "nv_m0|ONLY:ONFI-N11|+FAULT=50"
  "nv_m1|ONLY:ONFI-N11|+FAULT=50"
  "nv_m2|ONLY:ONFI-N11|+FAULT=50"
  "sdr_m5|ONLY:ONFI-C1|+FAULT=23"
  "nv_m0|ONLY:ONFI-C1|+FAULT=53"
  "nv_m3|ONLY:ONFI-C1|+FAULT=53"
  "nv_m5|ONLY:ONFI-C1|+FAULT=53"
  "ddr2_m0|ONLY:ONFI-C1|+FAULT=53"
  "ddr2_m3|ONLY:ONFI-C1|+FAULT=53"
  "ddr2_m10|ONLY:ONFI-C1|+FAULT=53"
  "ddr3_m0|ONLY:ONFI-C1|+FAULT=23"
  "ddr3_m5|ONLY:ONFI-C1|+FAULT=53"
  "ddr3_m13|ONLY:ONFI-C1|+FAULT=53"
  "ddr3_m20|ONLY:ONFI-C1|+FAULT=53"
  "ddr3_m22|ONLY:ONFI-C1|+FAULT=53"
  "ddr3_m13|ONLY:ONFI-D10|+FAULT=54"
  "ddr3_m15|ONLY:ONFI-D10|+FAULT=54"
  "ddr3_m16|ONLY:ONFI-D10|+FAULT=54"
  "ddr3_m19|ONLY:ONFI-D10|+FAULT=54"
  "ddr3_m20|ONLY:ONFI-D10|+FAULT=54"
  "ddr3_m21|ONLY:ONFI-D10|+FAULT=54"
  "ddr3_m22|ONLY:ONFI-D10|+FAULT=54"
  "sdr_m3|ONLY:ONFI-O3|+FAULT=55"
  "sdr_m5|ONLY:ONFI-O3|+FAULT=55"
  "sdr_m3|ONLY:ONFI-O2|+FAULT=56"
  "ddr2_m3|ONLY:ONFI-O2|+FAULT=56"
  "ddr3_m5|ONLY:ONFI-O2|+FAULT=56"
  "nv_m3|ONLY:ONFI-O1|+FAULT=57"
  "nv_m0|ONLY:ONFI-O1|+FAULT=57"
  "sdr_m0|ONLY:ONFI-V14|+ONFI_DEV_FAULT=tzq"
  "nv_m3|ONLY:ONFI-V14|+ONFI_DEV_FAULT=tzq"
  "ddr2_m3|ONLY:ONFI-V14|+ONFI_DEV_FAULT=tzq"
  "ddr3_m0|ONLY:ONFI-V14|+ONFI_DEV_FAULT=tzq"
  "ddr3_m20|ONLY:ONFI-V14|+ONFI_DEV_FAULT=tzq"
  "ddr3_m20|ONLY:ONFI-D1|+FAULT=52"
  "ddr3_m20|ONLY:ONFI-D2|+FAULT=30"
  "ddr3_m20|ONLY:ONFI-D3|+FAULT=31"
  "ddr3_m20|ONLY:ONFI-D6|+FAULT=34"
  "ddr3_m20|ONLY:ONFI-D7|+FAULT=35"
  "ddr3_m20|ONLY:ONFI-D8|+FAULT=36"
  "ddr3_m20|ONLY:ONFI-D9|+FAULT=37"
  "ddr3_m20|ONLY:ONFI-V8|+ONFI_DEV_FAULT=tdqsd"
  "ddr3_m20|ONLY:ONFI-V9|+ONFI_DEV_FAULT=tdqsre"
  "ddr3_m21|ONLY:ONFI-D1|+FAULT=52"
  "ddr3_m21|ONLY:ONFI-D2|+FAULT=30"
  "ddr3_m21|ONLY:ONFI-D3|+FAULT=31"
  "ddr3_m21|ONLY:ONFI-D6|+FAULT=34"
  "ddr3_m21|ONLY:ONFI-D7|+FAULT=35"
  "ddr3_m21|ONLY:ONFI-D8|+FAULT=36"
  "ddr3_m21|ONLY:ONFI-D9|+FAULT=37"
  "ddr3_m21|ONLY:ONFI-V8|+ONFI_DEV_FAULT=tdqsd"
  "ddr3_m21|ONLY:ONFI-V9|+ONFI_DEV_FAULT=tdqsre"
  "ddr3_m22|ONLY:ONFI-D1|+FAULT=52"
  "ddr3_m22|ONLY:ONFI-D2|+FAULT=30"
  "ddr3_m22|ONLY:ONFI-D3|+FAULT=31"
  "ddr3_m22|ONLY:ONFI-D6|+FAULT=34"
  "ddr3_m22|ONLY:ONFI-D7|+FAULT=35"
  "ddr3_m22|ONLY:ONFI-D8|+FAULT=36"
  "ddr3_m22|ONLY:ONFI-D9|+FAULT=37"
  "ddr3_m22|ONLY:ONFI-V8|+ONFI_DEV_FAULT=tdqsd"
  "ddr3_m22|ONLY:ONFI-V9|+ONFI_DEV_FAULT=tdqsre"
)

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
  if [ -n "${SKIP_BUILD:-}" ] && [ -x "$OUT_ROOT/$name/obj/Vtb" ]; then BUILT[$name]=0; return 0; fi
  local c opts
  for c in "${CONFIGS[@]}"; do
    IFS='|' read -r n o <<< "$c"
    [ "$n" = "$name" ] && opts=$o
  done
  # shellcheck disable=SC2086
  if "$HERE/tools/onfi/build.sh" "$name" "$OUT_ROOT/$name" $opts > "$OUT_ROOT/$name.build.log" 2>&1; then
    BUILT[$name]=0
  else
    echo "BUILD FAILED  $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"
    BUILT[$name]=1
  fi
  return "${BUILT[$name]}"
}

ran=0
i=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  tag="$name.$i"
  want "$name" "$tag" || continue
  if [ -n "${SHARD_N:-}" ] && [ $((i % SHARD_N)) -ne "${SHARD_K:-0}" ]; then continue; fi
  if ! build "$name"; then rc=1; continue; fi
  seedlist=("")
  if [ "$expect" = "PASS" ] && [ -n "${SEEDS:-}" ]; then seedlist=(); for s in $SEEDS; do seedlist+=("+ONFI_SEED=$s"); done; fi
  for sd in "${seedlist[@]}"; do
    log="$OUT_ROOT/$tag${sd:+.${sd#+ONFI_SEED=}}.run.log"
    # shellcheck disable=SC2086
    (cd "$OUT_ROOT/$name" && taskset -c "$CPUS" prlimit --as=$((16*1024*1024*1024)) -- timeout "$RUN_TIMEOUT" ./obj/Vtb $args $sd) > "$log" 2>&1
    ran=$((ran + 1))
    case "$expect" in
      PASS)
        if grep -q "ONFI E2E PASS$" "$log" && ! grep -q "VIOLATION \[\|E2E FAIL" "$log"; then
          echo "ok   $tag [$args $sd]: PASS" | tee -a "$SUMMARY"
        else echo "FAIL $tag [$args $sd]: expected PASS (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
      ONLY:*)
        rule=${expect#ONLY:}
        seen=$(grep -o "VIOLATION \[[^]]*\] [A-Z0-9-]*" "$log" | awk '{print $NF}' | sort -u | tr '\n' ' ')
        if grep -q "E2E FAIL" "$log" && ! grep -q "E2E PASS$" "$log" && [ "$seen" = "$rule " ]; then
          echo "ok   $tag [$args]: only $rule caught" | tee -a "$SUMMARY"
        else echo "FAIL $tag [$args]: want only $rule, saw [$seen] (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    esac
  done
done
echo "runs executed: $ran" | tee -a "$SUMMARY"
exit $rc
