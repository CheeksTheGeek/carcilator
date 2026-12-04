#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every usb4-int integration configuration under Carcilator and check the outcome lines.
# Usage: tools/usb4-int/run_all.sh [config-name ... | sweep]     (default: all configs and all their runs; `sweep`: the seed sweep of the traffic configs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/usb4int/out-int), CPUS (default 1-15,17-31), RUN_TIMEOUT (per run, default 1800 s), SKIP_BUILD=1, SEEDS (default 10), RUN_AS (address-space
#      cap of every run, default 8 GiB), JOBS (parallel runs of a sweep, default 4, never more than 6).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "USB4INT E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "USB4INT E2E FAIL" and the line "USB4INT RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted): the injected defect was caught by its own
#                   rule and by nothing else; a watchdog line or a run that ended for another reason is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/usb4int/out-int}
RUN_TIMEOUT=${RUN_TIMEOUT:-1800}
CPUS=${CPUS:-1-15,17-31}
SEEDS=${SEEDS:-10}
JOBS=${JOBS:-4}
[ "$JOBS" -le 6 ] || JOBS=6
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters (SCEN: 0 four Router scenario, 1 short chain, 2 short chain with CLx, 3 Inter-Domain handshake, 4 Host Router Reset, 5 Time Posting 10 s)
CONFIGS=(
  "long3|-G SCEN=0"
  "long4|-G SCEN=0 -G GEN4=1"
  "short3|-G SCEN=1 -G DEVS=2"
  "short4|-G SCEN=1 -G DEVS=2 -G GEN4=1"
  "clx3|-G SCEN=2 -G DEVS=2 -G GAP_US=100 -G PKTS=4"
  "clx4|-G SCEN=2 -G DEVS=2 -G GEN4=1 -G GAP_US=100 -G PKTS=4"
  "idom|-G SCEN=3"
  "hrr|-G SCEN=4"
  "post|-G SCEN=5"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated; empty: none)
RUNS=(
  "long3|PASS||tunneled>=100,pcie_ok>=20,usb3_ok>=20,dp_ok>=40"
  "long3|FAIL:U4-X1|+U4I_TFAULT=1"
  "long3|FAIL:U4-U2|+U4I_TFAULT=5"
  "long3|FAIL:U4-U3|+U4I_TFAULT=6"
  "long3|FAIL:U4-G2|+U4I_TFAULT=9"
  "long4|PASS||tunneled>=100,pcie_ok>=20,usb3_ok>=20,dp_ok>=40"
  "short3|PASS||tunneled>=20,pcie_ok>=10,usb3_ok>=10"
  "short3|FAIL:U4-X1|+U4I_TFAULT=1"
  "short4|PASS||tunneled>=20,pcie_ok>=10,usb3_ok>=10"
  "clx3|PASS||tunneled>=20,pcie_ok>=4,usb3_ok>=4"
  "clx4|PASS||tunneled>=20,pcie_ok>=4,usb3_ok>=4"
  "idom|PASS||inter_domain_exchanges>=4"
  "idom|FAIL:U4-S2|+U4I_RFAULT=2"
  "hrr|PASS||sim_us>=500000,reconnects>=2"
  "hrr|FAIL:U4-I10|+U4I_NFAULT=7"
  "post|PASS||sim_us>=10000000"
  "post|FAIL:U4-T10|+U4I_RFAULT=1"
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
  rules=$(grep -m1 '^USB4INT RULES' "$log" | sed 's/^USB4INT RULES \[[^]]*\] *//')
  pass=$(grep -c '^USB4INT E2E PASS' "$log"); fail=$(grep -c '^USB4INT E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
  case "$expect" in
    PASS)
      if [ "$pass" = 1 ] && [ "$fail" = 0 ] && ! grep -q 'VIOLATION' "$log"; then
        res="match"
        for k in $(echo "$need" | tr ',' ' '); do
          local min=1
          case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
          local v
          v=$(grep -m1 '^USB4INT E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
          if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
        done
      else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
    FAIL:*)
      local ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' ' ')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  local line="$name $pargs -> expect $expect: $res"
  echo "$line" | tee -a "$SUMMARY"
  case "$res" in match) echo ok >> "$OUT_ROOT/.ok" ;; *) echo bad >> "$OUT_ROOT/.bad"; grep -m2 -E '^USB4INT (E2E|VIOLATION)' "$log" | sed 's/^/    /' | tee -a "$SUMMARY" ;; esac
}

: > "$OUT_ROOT/.ok"; : > "$OUT_ROOT/.bad"
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; args=${c#*|}
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/usb4-int/build.sh" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; echo bad >> "$OUT_ROOT/.bad"; continue; }
  fi
  if [ "$SWEEP" = 1 ]; then
    # the long scenario, the short chains and the CLx chains with seeds that vary the traffic
    case " idom hrr post " in *" $name "*) continue ;; esac
    need=$(for r in "${RUNS[@]}"; do IFS='|' read -r rc expect pargs nd <<< "$r"; [ "$rc" = "$name" ] && [ "$expect" = PASS ] && { echo "$nd"; break; }; done)
    n=0
    for s in $(seq 1 "$SEEDS"); do
      run_one "$name" PASS "+U4I_SEED=$s +U4I_QUIET" "$need" &
      n=$((n+1))
      if [ "$n" -ge "$JOBS" ]; then wait -n; n=$((n-1)); fi
    done
    wait
    continue
  fi
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    run_one "$name" "$expect" "$pargs" "$need"
  done
done
n_ok=$(wc -l < "$OUT_ROOT/.ok"); n_bad=$(wc -l < "$OUT_ROOT/.bad")
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_bad" = 0 ]
