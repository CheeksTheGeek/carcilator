#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every sdx end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/sdx/run_all.sh [config-or-run-name ...]      (default: all)       Exit status 1 when a run failed OR when no run was selected.
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/sdx/out), CPUS (default 1-15,17-31), RUN_TIMEOUT (per run, default 600 s), PAR (parallel runs, default 4,
#      at most 6), RUN_MEM_GB (address space cap per run, default 16), SDX_TARGET_ROOT, SHARD_K / SHARD_N.
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs (scenario, fault and revision selection
# are plusargs, so a fault run needs no rebuild). Every run is bounded (timeout) and memory capped (prlimit --as). Outcomes:
#   PASS         the final "SDX E2E PASS" line, no VIOLATION line, no "E2E FAIL"
#   ONLY:<RULE>  "E2E FAIL" with a "VIOLATION [..] <RULE>" line and NO other rule id, no watchdog: the injected fault is caught by exactly its rule
#                (a fault run that merely hangs or fails for another reason never counts)
#   NONE:        the run finished (no watchdog) and the checker reported nothing although a fault was injected (the rule does not exist in the revision
#                the checker was told; the host's own scoreboard may still see the defect)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/sdx/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
CPUS=${CPUS:-1-15,17-31}
PAR=${PAR:-4}
[ "$PAR" -gt 6 ] && PAR=6
RUN_MEM_GB=${RUN_MEM_GB:-16}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | protocol | build-time parameters
CONFIGS=(
  "sdx_bus|bus|"
  "sdx_sx|sx|"
  "sdx_uhs2|uhs2|"
  "sdx_hc|hc|"
  "sdx_spi|spi|"
)

# config | expect | plusargs
RUNS=(
  "sdx_bus|PASS|+SDX_SC=phys_sduc"
  "sdx_bus|PASS|+SDX_SC=phys_sdhc"
  "sdx_bus|PASS|+SDX_SC=sdio"
  "sdx_bus|NONE:|+SDX_SC=phys_sduc +SDX_FAULT=cmd22_arg_rsvd +SDX_REV=6.00"
  "sdx_bus|NONE:|+SDX_SC=phys_sduc +SDX_FAULT=q44_respond +SDX_REV=5.10"
  "sdx_sx|PASS|+SDX_FAULT=none"
  "sdx_uhs2|PASS|+SDX_FAULT=none"
  "sdx_hc|PASS|+SDX_SC=sdhci"
  "sdx_spi|PASS|+SDX_FAULT=none"
  "sdx_hc|PASS|+SDX_SC=sdhci4 +SDX_HCVER=4.00"
  "sdx_hc|PASS|+SDX_SC=sdhci4 +SDX_HCVER=4.10"
  "sdx_hc|PASS|+SDX_SC=sdhci4 +SDX_HCVER=4.20"
)
# the fault runs: tools/sdx/negs.txt is generated from the fault enums by crates/sdx/tests/catalogue.rs (group | fault | side | rule)
while IFS='|' read -r grp fname side rule ver; do
  case "$grp" in '#'*|'') continue ;; esac
  case "$grp" in
    phys) RUNS+=("sdx_bus|ONLY:$rule|+SDX_SC=phys_sduc +SDX_FAULT=$fname") ;;
    sx)   RUNS+=("sdx_sx|ONLY:$rule|+SDX_FAULT=$fname") ;;
    sdio) RUNS+=("sdx_bus|ONLY:$rule|+SDX_SC=sdio +SDX_FAULT=$fname") ;;
    uhs2) RUNS+=("sdx_uhs2|ONLY:$rule|+SDX_FAULT=$fname") ;;
    hc)   RUNS+=("sdx_hc|ONLY:$rule|+SDX_SC=sdhci +SDX_FAULT=$fname") ;;
    sdio_spi) RUNS+=("sdx_spi|ONLY:$rule|+SDX_FAULT=$fname") ;;
    hc4)  RUNS+=("sdx_hc|ONLY:$rule|+SDX_SC=sdhci4 +SDX_HCVER=$ver +SDX_FAULT=$fname") ;;
  esac
done < "$HERE/tools/sdx/negs.txt"
[ -f "$HERE/tools/sdx/runs_extra.txt" ] && while IFS= read -r l; do
  case "$l" in '#'*|'') continue ;; esac
  case "$l" in CONFIG:*) CONFIGS+=("${l#CONFIG:}") ;; *) RUNS+=("$l") ;; esac
done < "$HERE/tools/sdx/runs_extra.txt"

if [ "${SDX_LIST:-}" = 1 ]; then
  # print "config|expect|plusargs" of every run and exit (tools/sdx/sweep.sh reads this)
  for r in "${RUNS[@]}"; do echo "$r"; done
  exit 0
fi
FILTER=("$@")
want() { # does the filter select config $1 / run $2 ?
  [ "${#FILTER[@]}" -eq 0 ] && return 0
  for f in "${FILTER[@]}"; do if [ "$f" = "$1" ] || [ "$f" = "$2" ]; then return 0; fi; done
  return 1
}

build() { # build <config>: 0 when built
  local name=$1 c n p o proto="" opts=""
  for c in "${CONFIGS[@]}"; do
    IFS='|' read -r n p o <<< "$c"
    if [ "$n" = "$name" ]; then proto=$p; opts=$o; fi
  done
  [ -n "$proto" ] || { echo "no config $name"; return 1; }
  [ -x "$OUT_ROOT/$name/obj/Vtb" ] && [ -z "${SDX_REBUILD:-}" ] && return 0
  # shellcheck disable=SC2086
  "$HERE/tools/sdx/build.sh" "$proto" "$name" "$OUT_ROOT/$name" $opts > "$OUT_ROOT/$name.build.log" 2>&1
}

judge() { # judge <expect> <log> <tag> <args>: prints ok/FAIL line, returns 0 on ok
  local expect=$1 log=$2 tag=$3 args=$4
  case "$expect" in
    PASS)
      if grep -q "E2E PASS$" "$log" && ! grep -q "VIOLATION \[\|E2E FAIL" "$log"; then
        echo "ok   $tag [$args]: $(grep -m1 'E2E PASS \[' "$log" | cut -c1-100)"; return 0
      fi
      echo "FAIL $tag [$args]: expected PASS (see $log)"; return 1 ;;
    NONE:*)
      if grep -q "SDX VIOLATIONS: 0" "$log" && ! grep -q "VIOLATION \[\|watchdog" "$log"; then
        echo "ok   $tag [$args]: the fault is not a rule of the revision: nothing reported"; return 0
      fi
      echo "FAIL $tag [$args]: expected no violation (see $log)"; return 1 ;;
    ONLY:*)
      local rule=${expect#ONLY:} seen extra="" r
      seen=$(grep -o "VIOLATION \[[^]]*\] SDX-[A-Z0-9]*" "$log" | awk '{print $NF}' | sort -u | tr '\n' ' ')
      for r in $seen; do [ "$r" = "$rule" ] || extra="$extra $r"; done
      if grep -q "E2E FAIL" "$log" && ! grep -q "watchdog" "$log" && ! grep -q "E2E PASS$" "$log" && grep -q "VIOLATION \[[^]]*\] $rule " "$log" && [ -z "$extra" ]; then
        echo "ok   $tag [$args]: only $rule caught: $(grep -m1 "VIOLATION \[[^]]*\] $rule " "$log" | cut -c1-140)"; return 0
      fi
      echo "FAIL $tag [$args]: want only $rule, saw [$seen] (see $log)"; return 1 ;;
  esac
  echo "FAIL $tag: unknown expectation $expect"; return 1
}

# builds first (sequential: each is a full Carcilator + cargo build), only the configs of selected runs
declare -A NEED
i=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  want "$name" "$name.$i" || continue
  if [ -n "${SHARD_N:-}" ] && [ $((i % SHARD_N)) -ne "${SHARD_K:-0}" ]; then continue; fi
  NEED[$name]=1
done
rc=0
declare -A BUILT
for name in "${!NEED[@]}"; do
  if build "$name"; then BUILT[$name]=0; else echo "BUILD FAILED  $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; BUILT[$name]=1; rc=1; fi
done

N=0
running=0
i=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  tag="$name.$i"
  want "$name" "$tag" || continue
  if [ -n "${SHARD_N:-}" ] && [ $((i % SHARD_N)) -ne "${SHARD_K:-0}" ]; then continue; fi
  [ "${BUILT[$name]:-1}" = 0 ] || { rc=1; continue; }
  N=$((N + 1))
  log="$OUT_ROOT/$tag.run.log"
  (
    # shellcheck disable=SC2086
    (cd "$OUT_ROOT/$name" && taskset -c "$CPUS" timeout "$RUN_TIMEOUT" prlimit --as=$((RUN_MEM_GB * 1024 * 1024 * 1024)) -- ./obj/Vtb $args) > "$log" 2>&1
    judge "$expect" "$log" "$tag" "$args" > "$OUT_ROOT/$tag.res"
    echo $? >> "$OUT_ROOT/$tag.res"
  ) &
  running=$((running + 1))
  if [ "$running" -ge "$PAR" ]; then wait -n; running=$((running - 1)); fi
done
wait
# collect in run order
passed=0
i=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  tag="$name.$i"
  [ -f "$OUT_ROOT/$tag.res" ] || continue
  want "$name" "$tag" || continue
  head -n -1 "$OUT_ROOT/$tag.res" | tee -a "$SUMMARY"
  if [ "$(tail -n 1 "$OUT_ROOT/$tag.res")" = 0 ]; then passed=$((passed + 1)); else rc=1; fi
  rm -f "$OUT_ROOT/$tag.res"
done
echo "SDX run_all: $passed/$N runs ok" | tee -a "$SUMMARY"
if [ "$N" -eq 0 ]; then echo "SDX run_all: FAIL no run was selected or ran"; exit 1; fi
[ "$passed" -eq "$N" ] || rc=1
exit $rc
