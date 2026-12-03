#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every cxl end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/cxl/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/cxl1/out), JOBS (parallel simulation jobs, default 4, at most 6), RUN_TIMEOUT (per run, default 600 s), SKIP_BUILD=1,
#      SEEDS (a list of seeds; every PASS run of the matrix is repeated for each, default empty), CPUS (default 1-15,17-31).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "CXL E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "CXL E2E FAIL" and the line "CXL RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted): the injected defect was caught by its own
#                   rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count; it exits 1 when nothing ran or anything mismatched.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/cxl1/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
JOBS=${JOBS:-4}
[ "$JOBS" -gt 6 ] && JOBS=6
CPUS=${CPUS:-1-15,17-31}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/cxl1/tmp}
mkdir -p "$OUT_ROOT" "$TMPDIR"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters (testbench parameters; CAPS = Phase 1 advertisement of host and device: IO 2, MEM 4, CACHE 8, 68B/VH 16, LOPT 0x800, PBR 0x40000)
CONFIGS=(
  "m68|-G CAPS=30"
  "s256|-G CAPS=30 -G PCIE_FLIT=1"
  "l256|-G CAPS=2078 -G PCIE_FLIT=1"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated; empty: none)
RUNS=(
  "m68|PASS||almps_dn>=1,almps_up>=1"
  "s256|PASS||almps_dn>=1,almps_up>=1"
  "l256|PASS||almps_dn>=1,almps_up>=1"
  "m68|FAIL:CXL-FB1|+FAULT=1"
  "m68|FAIL:CXL-AM1|+FAULT=3"
)

SEL=("$@")
want() { [ ${#SEL[@]} -eq 0 ] && return 0; local c; for c in "${SEL[@]}"; do [ "$c" = "$1" ] && return 0; done; return 1; }

build() {
  local name=$1 params=$2 args=() p
  for p in $params; do [ "$p" = "-G" ] && continue; args+=(-G "$p"); done
  [ "${SKIP_BUILD:-0}" = 1 ] && return 0
  mkdir -p "$OUT_ROOT/$name"
  rm -rf "$OUT_ROOT/$name/obj"
  CPUS=$CPUS "$HERE/tools/cxl/build.sh" "$name" "$OUT_ROOT/$name" "${args[@]}" > "$OUT_ROOT/$name/build.log" 2>&1 || { echo "BUILD FAIL $name (see $OUT_ROOT/$name/build.log)" | tee -a "$SUMMARY"; return 1; }
}

declare -A BUILT
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; params=${c#*|}
  want "$name" || continue
  if build "$name" "$params"; then BUILT[$name]=1; fi
done

run_one() {
  local idx=$1 name=$2 expect=$3 plus=$4 need=$5 seed=${6:-}
  local log="$OUT_ROOT/$name/run$idx${seed:+.s$seed}.log" res="MISMATCH" detail=""
  # shellcheck disable=SC2086
  taskset -c "$CPUS" prlimit --as=8589934592 -- timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" +CXL_QUIET $plus ${seed:++SEED=$seed} > "$log" 2>&1
  local ids pass
  ids=$(sed -n 's/^CXL RULES \[[^]]*\] *//p' "$log" | tail -1)
  pass=$(grep -c '^CXL E2E PASS' "$log")
  if [ "$expect" = PASS ]; then
    if [ "$pass" -ge 1 ] && [ -z "$ids" ]; then
      res=match
      local line n v
      line=$(grep '^CXL E2E PASS' "$log" | tail -1)
      for n in ${need//,/ }; do
        local k=${n%%>=*} m=${n#*>=}; [ "$m" = "$n" ] && m=1
        v=$(sed -n "s/.* $k=\([0-9]*\).*/\1/p" <<<"$line")
        if [ -z "$v" ] || [ "$v" -lt "$m" ]; then res=MISMATCH; detail="counter $k=${v:-missing} < $m"; fi
      done
    else detail="got: $(grep -m1 '^CXL E2E' "$log") rules=[$ids]"; fi
  else
    local want_ids=${expect#FAIL:}
    want_ids=$(tr ' ' '\n' <<<"$want_ids" | sort | tr '\n' ' ' | sed 's/ $//')
    if grep -q '^CXL E2E FAIL' "$log" && ! grep -q watchdog "$log" && [ "$ids" = "$want_ids" ]; then res=match; else detail="wanted [$want_ids] got [$ids] $(grep -m1 '^CXL E2E' "$log")"; fi
  fi
  echo "$res $name run$idx${seed:+ seed=$seed} expect=$expect plus='$plus' $detail" >> "$SUMMARY"
  echo "$res $name run$idx${seed:+ seed=$seed} expect=$expect plus='$plus' $detail"
}

n=0
pids=()
idx=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect plus need <<<"$r"
  idx=$((idx + 1))
  want "$name" || continue
  [ -n "${BUILT[$name]:-}" ] || [ "${SKIP_BUILD:-0}" = 1 ] || continue
  seeds=("")
  [ "$expect" = PASS ] && [ -n "${SEEDS:-}" ] && seeds=("" $SEEDS)
  for s in "${seeds[@]}"; do
    run_one "$idx" "$name" "$expect" "$plus" "$need" "$s" &
    pids+=($!)
    n=$((n + 1))
    while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do sleep 1; done
  done
done
wait
ok=$(grep -c '^match' "$SUMMARY")
bad=$(grep -c '^MISMATCH\|^BUILD FAIL' "$SUMMARY")
echo "runs: $n  match: $ok  mismatch: $bad"
[ "$n" -gt 0 ] && [ "$bad" -eq 0 ] && [ "$ok" -eq "$n" ]
