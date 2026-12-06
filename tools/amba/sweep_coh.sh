#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Seed sweep of the coherent-system (ACE, CHI) end-to-end testbenches: runs every CLEAN configuration of tools/amba/run_coh.sh once per seed
# (`+AMBA_SEED=<n>`) on the binaries that run_coh.sh built (the SAME OUT_ROOT: a run with another OUT_ROOT finds no binary and fails). A run passes
# under the criteria of run_coh.sh for a clean run: "AMBA E2E PASS" present, no VIOLATION / SCOREBOARD / "AMBA E2E FAIL" / STALLED line, the NEED
# pattern present; a timeout is a failure. A fault run is a clean binary plus one flag and is not swept (its seed would change where the fault lands, not
# what it proves).
# Usage: tools/amba/sweep_coh.sh <seeds> [name ...]     seeds: N (1..N), A-B or a comma list; names: configurations (default: every clean one)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/amba/out-coh), JOBS (parallel runs, default 8), RUN_TIMEOUT (s, default 900), CPUS (default 1-15,17-31).
# Output: one line per failing run, then `SWEEP <config>: <pass>/<total>` per configuration and the total; exit status 1 on any failure or any configuration
# with no run.
set -u
SEEDS=${1:?seeds}; shift
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/amba/out-coh}
JOBS=${JOBS:-8}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-15,17-31}
case "$SEEDS" in
  *,*) SEEDLIST=${SEEDS//,/ } ;;
  *-*) SEEDLIST=$(seq "${SEEDS%-*}" "${SEEDS#*-}" | tr '\n' ' ') ;;
  *) SEEDLIST=$(seq 1 "$SEEDS" | tr '\n' ' ') ;;
esac
# the variables and the CONFIGS table of run_coh.sh, verbatim
eval "$(sed -n '/^ACE_RTL=/,/^)$/p' "$HERE/tools/amba/run_coh.sh")"
RES="$OUT_ROOT/sweep"
mkdir -p "$RES"
: > "$RES/jobs.txt"
for c in "${CONFIGS[@]}"; do
  IFS=';' read -r name expect need opts runargs <<< "$c"
  [ "$expect" = PASS ] || continue
  if [ $# -gt 0 ]; then case " $* " in *" $name "*) ;; *) continue ;; esac; fi
  bin="$OUT_ROOT/$name/obj/Vtb"
  [ "${opts#twin:}" != "$opts" ] && bin="$OUT_ROOT/${opts#twin:}/obj/Vtb"
  for s in $SEEDLIST; do
    printf '%s\t%s\t%s\t%s\t%s\n' "$name" "$s" "$bin" "$need" "$runargs" >> "$RES/jobs.txt"
  done
done
[ -s "$RES/jobs.txt" ] || { echo "no clean configuration selected"; exit 1; }
one() { # name seed bin need runargs
  local name=$1 s=$2 bin=$3 need=$4 runargs=$5 log
  log="$RES/$name.seed$s.log"
  if [ ! -x "$bin" ]; then echo "FAIL $name seed $s: no binary $bin"; return; fi
  # shellcheck disable=SC2086
  taskset -c "$CPUS" prlimit --as=8589934592 timeout "$RUN_TIMEOUT" "$bin" $runargs +AMBA_SEED="$s" > "$log" 2>&1
  if grep -q "^AMBA E2E PASS" "$log" && ! grep -q "VIOLATION\|SCOREBOARD\|AMBA E2E FAIL\|STALLED" "$log" && grep -qE "${need:-.}" "$log"; then
    echo "ok   $name seed $s"
  else
    echo "FAIL $name seed $s: see $log"
  fi
}
# a pool of at most JOBS background runs
: > "$RES/results.txt"
n=0
while IFS=$'\t' read -r name s bin need runargs; do
  one "$name" "$s" "$bin" "$need" "$runargs" >> "$RES/results.txt" &
  n=$((n + 1))
  if [ $((n % JOBS)) -eq 0 ]; then wait; fi
done < "$RES/jobs.txt"
wait
grep '^FAIL' "$RES/results.txt"
rc=0
total=0; pass=0
for n in $(cut -f1 "$RES/jobs.txt" | sort -u); do
  t=$(grep -c "^\(ok  \|FAIL\) $n seed " "$RES/results.txt"); p=$(grep -c "^ok   $n seed " "$RES/results.txt")
  echo "SWEEP $n: $p/$t"
  total=$((total + t)); pass=$((pass + p))
  [ "$t" -gt 0 ] && [ "$p" -eq "$t" ] || rc=1
done
echo "SWEEP total: $pass/$total"
exit $rc
