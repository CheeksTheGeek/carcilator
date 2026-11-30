#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The dual-lane / fallback / loopback Carcilator configurations of the second x2 package (Gen 2x2, Table 7-15 fallback, Loopback / BERT). Same outcome rules and the same loop as
# run_all.sh (which is unchanged and still runs its own configurations); run both for the full gate.
# Usage: tools/usb3/run_ext.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/usb3/out), CPUS (default 2: strictly one core), RUN_TIMEOUT (per run, default 900 s), SKIP_BUILD=1.
#   PASS            the final "USB3 E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "USB3 E2E FAIL" and the line "USB3 RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted); a watchdog line is never a pass of a fault run
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/usb3/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-2}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary_ext.txt"
: > "$SUMMARY"

CONFIGS=(
  "x22|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G HCAP2=1 -G HX2=1 -G CAP2=1 -G X2=1 -G LANES=2"
  "x22fb|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G HCAP2=1 -G HX2=1 -G CAP2=1 -G X2=1 -G LANES=2 -G FB=1 -G ACT_TO=1200000"
  "x22nb|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G HCAP2=1 -G HX2=1 -G CAP2=1 -G X2=1 -G LANES=2 -G NOTIFY_BURST=9"
)

NEED="controls,bulk_out,bulk_in,u1_entries,u2_entries,ux_exits,itps,hp_tx,hp_rx"
NEED2="$NEED,neg,gen2"
RUNS=(
  "x22|PASS|+USB3_SIZES=64,300|$NEED2,x2"
  "x22|PASS|+USB3_LANESKEW=7 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2"
  "x22|FAIL:U3-W1|+USB3_LANESKEW=8 +USB3_SIZES=64"
  "x22|FAIL:U3-W2|+FAULT=59 +USB3_SIZES=64"
  "x22|FAIL:U3-W3|+FAULT=60 +USB3_SIZES=64"
  "x22|FAIL:U3-W4|+FAULT=61 +USB3_SIZES=64"
  "x22|FAIL:U3-W5|+FAULT=63 +USB3_SIZES=64"
  "x22nb|PASS|+USB3_DNHOLD=3000 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,notifs"
  "x22nb|FAIL:U3-L4|+FAULT=36 +USB3_DNHOLD=3000 +USB3_SIZES=64"
  "x22fb|PASS|+USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2"
  "x22fb|PASS|+FAULT=49 +USB3_SIZES=64,300|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,fb,x1_end"
)

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; args=${c#*|}
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/usb3/build.sh" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    log="$OUT_ROOT/$name.$(echo "$pargs" | tr -c 'A-Za-z0-9=\n' '_').log"
    # shellcheck disable=SC2086
    taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs > "$log" 2>&1
    rules=$(grep -m1 '^USB3 RULES' "$log" | sed 's/^USB3 RULES \[[^]]*\] *//')
    pass=$(grep -c '^USB3 E2E PASS' "$log"); fail=$(grep -c '^USB3 E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
    case "$expect" in
      PASS)
        if [ "$pass" = 1 ] && [ "$fail" = 0 ] && ! grep -q 'VIOLATION' "$log"; then
          res="match"
          for k in $(echo "$need" | tr ',' ' '); do
            min=1
            case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
            v=$(grep -m1 '^USB3 E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
            if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
          done
        else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
      FAIL:*)
        ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' ' ')
        if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
    esac
    line="$name $pargs -> expect $expect: $res"
    echo "$line" | tee -a "$SUMMARY"
    case "$res" in match) n_ok=$((n_ok+1)) ;; *) n_bad=$((n_bad+1)) ;; esac
    grep -m2 -E '^USB3 E2E (PASS|FAIL)' "$log" | sed 's/^/    /' | tee -a "$SUMMARY"
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_bad" = 0 ]
