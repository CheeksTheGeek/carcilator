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
  "loop|-G TSEQ_SETS=64 -G QUIET=100 -G LOOP=1"
  "g2loop|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G LOOP=1"
  "x22loop|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G HCAP2=1 -G HX2=1 -G CAP2=1 -G X2=1 -G LANES=2 -G LOOP=1"
  "loopl|-G TSEQ_SETS=64 -G QUIET=100 -G LOOP=1 -G LOOP_LATE=600"
  "x2pol|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G NEG=1 -G HCAP2=0 -G HX2=1 -G CAP2=0 -G X2=1 -G LANES=2"
  "x2iso|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G ISO=1 -G NEG=1 -G HCAP2=0 -G HX2=1 -G CAP2=0 -G X2=1 -G LANES=2"
  "x2dpm|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G PM=1 -G DEV_PM_IDLE=20000 -G ECHO_DELAY=40000 -G DEV_WAKE=1 -G U3_WAKE=30000 -G NEG=1 -G HCAP2=0 -G HX2=1 -G CAP2=0 -G X2=1 -G LANES=2"
  "x2rst|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G PM=3 -G ECHO_DELAY=40000 -G WARM=400000 -G WARM_DET=150000 -G NEG=1 -G HCAP2=0 -G HX2=1 -G CAP2=0 -G X2=1 -G LANES=2"
  "x22iso|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G ISO=1 -G NEG=1 -G HCAP2=1 -G HX2=1 -G CAP2=1 -G X2=1 -G LANES=2"
  "x22dpm|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G PM=1 -G DEV_PM_IDLE=20000 -G ECHO_DELAY=40000 -G DEV_WAKE=1 -G U3_WAKE=30000 -G NEG=1 -G HCAP2=1 -G HX2=1 -G CAP2=1 -G X2=1 -G LANES=2"
  "x22rst|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G PM=3 -G ECHO_DELAY=40000 -G WARM=400000 -G WARM_DET=250000 -G NEG=1 -G HCAP2=1 -G HX2=1 -G CAP2=1 -G X2=1 -G LANES=2"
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
  "x22|PASS|+USB3_POLARITY=1 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,pol"
  "x22|PASS|+USB3_POLARITY=2 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,pol"
  "x22|PASS|+USB3_POLARITY=3 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,pol"
  "x22|FAIL:U3-PIPE-12|+FAULT=67 +USB3_POLARITY=2 +USB3_SIZES=64"
  "x22|PASS|+USB3_BHERR=1,1 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2"
  "x22|PASS|+USB3_BHERR=3,1 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,recoveries"
  "x22|FAIL:U3-PIPE-13|+FAULT=69 +USB3_BHERR=3,1 +USB3_SIZES=64"
  "x22|PASS|+USB3_BHERR=3,0 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,recoveries"
  "x22|PASS|+USB3_BHERR=3,2 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,recoveries"
  "x22|FAIL:U3-PIPE-13|+FAULT=69 +USB3_BHERR=3,2 +USB3_SIZES=64"
  "x22|PASS|+USB3_NOSCR +USB3_SIZES=64,300|$NEED2,x2,scr_off"
  "x22|FAIL:U3-G10|+USB3_NOSCR +FAULT=79 +USB3_SIZES=64"
  "x22|FAIL:U3-P1|+FAULT=75 +USB3_SIZES=64"
  "x22|PASS|+FAULT=77 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,u1_entries"
  "x22nb|PASS|+USB3_DNHOLD=3000 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,notifs"
  "x22nb|FAIL:U3-L4|+FAULT=36 +USB3_DNHOLD=3000 +USB3_SIZES=64"
  "x22fb|PASS|+USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2"
  "x22fb|PASS|+FAULT=49 +USB3_SIZES=64,300|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen2,x2,fb,x1_end"
  "loop|PASS||lb_exits,bcnt>=2,bdat>=900,probes"
  "loop|PASS|+USB3_LOOPREC|lb_exits,bcnt>=2,bdat>=900,recoveries"
  "loop|FAIL:U3-B1|+USB3_LOOPREC +FAULT=64"
  "loop|FAIL:U3-B1|+FAULT=64"
  "loop|FAIL:U3-B2|+USB3_LOOPFAULT=100 +USB3_BERTERR=1"
  "loop|FAIL:U3-B3|+FAULT=65"
  "loop|FAIL:U3-B4|+FAULT=66"
  "loop|FAIL:U3-B5|+USB3_EXITBURST=5000"
  "g2loop|PASS||lb_exits,lb_blk>=500,neg,gen2"
  "g2loop|PASS|+USB3_LOOPREC|lb_exits,lb_blk>=500,neg,gen2,recoveries"
  "g2loop|FAIL:U3-B6|+USB3_LOOPREC +FAULT=70"
  "g2loop|FAIL:U3-B6|+FAULT=70"
  "x22loop|PASS||lb_exits,lb_blk>=500,neg,gen2,x2"
  "x22loop|PASS|+USB3_LOOPREC|lb_exits,lb_blk>=500,neg,gen2,x2,recoveries"
  "x22loop|FAIL:U3-B6|+FAULT=70"
  "x22loop|FAIL:U3-B6|+FAULT=74"
  "loopl|PASS||lb_exits,bcnt>=2,bdat>=900,probes>=2"
  "loopl|FAIL:|+USB3_NOWAIT"
  "x2pol|PASS|+USB3_POLARITY=1 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,x2,pol"
  "x2pol|PASS|+USB3_POLARITY=2 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,x2,pol"
  "x2pol|PASS|+USB3_POLARITY=3 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,x2,pol"
  "x2pol|FAIL:U3-PIPE-12|+FAULT=67 +USB3_POLARITY=2 +USB3_SIZES=64"
  "x2pol|PASS|+USB3_HOSTPOL=1 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,x2,hpol"
  "x2pol|PASS|+USB3_HOSTPOL=2 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,x2,hpol"
  "x2pol|PASS|+USB3_HOSTPOL=3 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,x2,hpol>=2"
  "x2iso|PASS|+USB3_SIZES=64|controls,bulk_out,bulk_in,streams,iso_intervals,iso_out,streams_out,so_retries,so_bursts,neg,x2"
  "x2iso|FAIL:U3-I1|+FAULT=15 +USB3_SIZES=64"
  "x2dpm|PASS|+USB3_SIZES=64,300|controls,bulk_out,bulk_in,u1_entries,u2_entries,u3_entries,dev_ux_entries,dev_exits,notifs,neg,x2"
  "x2dpm|FAIL:U3-P8|+FAULT=6 +USB3_SIZES=64"
  "x2dpm|FAIL:U3-P9|+FAULT=7 +USB3_SIZES=64"
  "x2dpm|FAIL:U3-P4|+FAULT=8 +USB3_SIZES=64"
  "x2dpm|FAIL:U3-X8|+FAULT=9 +USB3_SIZES=64 +USB3_NOWAKE_ENABLE"
  "x2dpm|FAIL:U3-P2|+FAULT=10 +USB3_SIZES=64"
  "x2dpm|FAIL:U3-X10|+USB3_HOSTFAULT +USB3_SIZES=64"
  "x2dpm|FAIL:U3-P12|+FAULT=14 +USB3_SIZES=64"
  "x2rst|PASS|+USB3_SIZES=64|controls,bulk_out,bulk_in,itps,hp_tx,hp_rx,hot_resets,warm_resets,neg,x2"
  "x2rst|FAIL:U3-X9|+FAULT=11 +USB3_SIZES=64"
  "x2rst|FAIL:U3-T4|+FAULT=12 +USB3_SIZES=64"
  "x2rst|FAIL:U3-P11|+FAULT=76 +USB3_SIZES=64"
  "x2rst|FAIL:U3-P10|+USB3_WARMSHORT +USB3_SIZES=64"
  "x22iso|PASS|+USB3_SIZES=64|controls,bulk_out,bulk_in,streams,iso_intervals,iso_out,streams_out,so_retries,so_bursts,neg,gen2,x2"
  "x22iso|FAIL:U3-I1|+FAULT=15 +USB3_SIZES=64"
  "x22dpm|PASS|+USB3_SIZES=64,300|controls,bulk_out,bulk_in,u1_entries,u2_entries,u3_entries,dev_ux_entries,dev_exits,notifs,neg,gen2,x2"
  "x22dpm|FAIL:U3-P8|+FAULT=6 +USB3_SIZES=64"
  "x22dpm|FAIL:U3-P9|+FAULT=7 +USB3_SIZES=64"
  "x22dpm|FAIL:U3-P4|+FAULT=8 +USB3_SIZES=64"
  "x22dpm|FAIL:U3-X8|+FAULT=9 +USB3_SIZES=64 +USB3_NOWAKE_ENABLE"
  "x22dpm|FAIL:U3-P2|+FAULT=10 +USB3_SIZES=64"
  "x22dpm|FAIL:U3-X10|+USB3_HOSTFAULT +USB3_SIZES=64"
  "x22dpm|FAIL:U3-P12|+FAULT=14 +USB3_SIZES=64"
  "x22rst|PASS|+USB3_SIZES=64|controls,bulk_out,bulk_in,itps,hp_tx,hp_rx,hot_resets,warm_resets,neg,gen2,x2"
  "x22rst|FAIL:U3-X9|+FAULT=11 +USB3_SIZES=64"
  "x22rst|FAIL:U3-T4|+FAULT=12 +USB3_SIZES=64"
  "x22rst|FAIL:U3-P11|+FAULT=76 +USB3_SIZES=64"
  "x22rst|FAIL:U3-P10|+USB3_WARMSHORT +USB3_SIZES=64"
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
