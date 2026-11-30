#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every usb3 end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/usb3/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/usb3/out), CPUS (default 2: strictly one core), RUN_TIMEOUT (per run, default 900 s), SKIP_BUILD=1.
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "USB3 E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "USB3 E2E FAIL" and the line "USB3 RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted): the injected defect was caught by its own
#                   rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/usb3/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-2}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters. "quick" scales Rx.Detect.Quiet and the TSEQ count (defined here, README); "spec" runs the specification values (12 ms, 65536 TSEQ sets)
CONFIGS=(
  "quick|-G TSEQ_SETS=64 -G QUIET=100"
  "spec|"
  "rst|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G PM=3 -G ECHO_DELAY=40000 -G WARM=25000 -G WARM_DET=5000"
  "rstu|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G PM=3 -G ECHO_DELAY=40000 -G WARM=400000 -G WARM_DET=150000"
  "iso|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G ISO=1"
  "dpm|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G PM=1 -G DEV_PM_IDLE=20000 -G ECHO_DELAY=40000 -G DEV_WAKE=1 -G U3_WAKE=30000"
  "g2|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1"
  "g1f|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G CAP2=0"
  "g2rst|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G PM=3 -G ECHO_DELAY=40000 -G WARM=400000 -G WARM_DET=250000 -G NEG=1"
  "g2full|-G TSEQ_SETS=524288 -G QUIET=100 -G NEG=1"
  "nb|-G TSEQ_SETS=64 -G QUIET=100 -G NOTIFY_BURST=6"
  "g2nb|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G NOTIFY_BURST=6"
  "ssfb|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G HNEG=0"
  "comp|-G TSEQ_SETS=64 -G QUIET=40000 -G POLL_TO=100000"
  "g2comp|-G TSEQ_SETS=64 -G QUIET=40000 -G POLL_TO=100000 -G NEG=1"
  "acto|-G TSEQ_SETS=64 -G QUIET=40000 -G ACT_TO=120000"
  "g2acto|-G TSEQ_SETS=64 -G QUIET=40000 -G ACT_TO=120000 -G NEG=1"
  "g2dpm|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G PM=1 -G DEV_PM_IDLE=20000 -G ECHO_DELAY=40000 -G DEV_WAKE=1 -G U3_WAKE=30000 -G NEG=1"
  "g2iso|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G ISO=1 -G NEG=1"
  "x2neg1|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G HCAP2=0 -G HX2=1 -G CAP2=0 -G LANES=2"
  "x2neg2|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G HCAP2=0 -G HX2=1 -G CAP2=1 -G LANES=2"
  "x2|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1 -G HCAP2=0 -G HX2=1 -G CAP2=0 -G X2=1 -G LANES=2"
  "x2f|-G TSEQ_SETS=64 -G QUIET=100 -G UX=0 -G NEG=1 -G HCAP2=0 -G HX2=1 -G CAP2=0 -G X2=1 -G LANES=2"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated; empty: none)
NEED="controls,bulk_out,bulk_in,u1_entries,u2_entries,ux_exits,itps,hp_tx,hp_rx"
# Gen 2x1 negotiated (neg = the host ran SCD / LBPM, gen2 = the PHY went to 10 GT/s), Gen 1 fallback (RTL capable of Gen 1 only: gen1 = negotiated and never left 5 GT/s)
NEED2="$NEED,neg,gen2"
NEED1="$NEED,neg,gen1"
RUNS=(
  "quick|PASS||$NEED"
  "quick|PASS|+USB3_SEED=7 +USB3_SIZES=3,64,65,128,129,500,2048|$NEED"
  "quick|PASS|+USB3_HOSTPOL=1 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,hpol"
  "quick|PASS|+USB3_NOLPMA +USB3_UXDELAY=500 +USB3_SIZES=64|$NEED"
  "quick|FAIL:U3-P14|+USB3_NOLPMA +USB3_UXDELAY=500 +FAULT=80 +USB3_SIZES=64"
  "quick|FAIL:U3-K1|+FAULT=1"
  "quick|FAIL:U3-L5|+FAULT=2"
  "quick|FAIL:U3-L1|+FAULT=3"
  "quick|FAIL:U3-P4|+FAULT=4"
  "quick|FAIL:U3-T1|+FAULT=5"
  "quick|FAIL:U3-D1|+FAULT=51"
  "quick|FAIL:U3-D2|+FAULT=52"
  "quick|FAIL:U3-D3|+FAULT=53"
  "quick|FAIL:U3-D4|+FAULT=54"
  "quick|FAIL:U3-D5|+FAULT=57"
  "spec|PASS||$NEED"
  "dpm|PASS|+USB3_SIZES=64,300|controls,bulk_out,bulk_in,u1_entries,u2_entries,u3_entries,dev_ux_entries,dev_exits,notifs"
  "dpm|FAIL:U3-P8|+FAULT=6 +USB3_SIZES=64"
  "dpm|FAIL:U3-P9|+FAULT=7 +USB3_SIZES=64"
  "dpm|FAIL:U3-P4|+FAULT=8 +USB3_SIZES=64"
  "dpm|FAIL:U3-X8|+FAULT=9 +USB3_SIZES=64 +USB3_NOWAKE_ENABLE"
  "dpm|FAIL:U3-P2|+FAULT=10 +USB3_SIZES=64"
  "dpm|FAIL:U3-X10|+USB3_HOSTFAULT +USB3_SIZES=64"
  "dpm|FAIL:U3-P12|+FAULT=14 +USB3_SIZES=64"
  "dpm|PASS|+USB3_NOLPMA +USB3_SIZES=64,300|controls,bulk_out,bulk_in,u1_entries,u2_entries,u3_entries,dev_ux_entries,dev_exits,notifs"
  "dpm|FAIL:U3-P15|+USB3_U3FAULT=2 +USB3_SIZES=64"
  "dpm|FAIL:U3-P13|+USB3_UXEXIT=400 +FAULT=78 +USB3_NOUXTIMER +USB3_SIZES=64"
  "iso|PASS|+USB3_SIZES=64|controls,bulk_out,bulk_in,streams,iso_intervals,iso_out,streams_out,so_retries,so_bursts"
  "iso|FAIL:U3-I1|+FAULT=15 +USB3_SIZES=64"
  "iso|FAIL:U3-I2|+USB3_ISOFAULT +USB3_SIZES=64"
  "iso|FAIL:U3-I3|+FAULT=16 +USB3_SIZES=64"
  "iso|FAIL:U3-I4|+FAULT=17 +USB3_SIZES=64"
  "iso|FAIL:U3-S1|+FAULT=18 +USB3_SIZES=64"
  "iso|FAIL:U3-S2|+FAULT=19 +USB3_SIZES=64"
  "iso|FAIL:U3-S3|+USB3_STREAMFAULT +USB3_SIZES=64"
  "iso|FAIL:U3-I5|+USB3_ISOOUTFAULT=1 +USB3_SIZES=64"
  "iso|FAIL:U3-I6|+USB3_ISOOUTFAULT=2 +USB3_SIZES=64"
  "iso|FAIL:U3-I7|+FAULT=50 +USB3_SIZES=64"
  "iso|FAIL:U3-S4|+FAULT=55 +USB3_SIZES=64"
  "iso|FAIL:U3-S5|+FAULT=56 +USB3_SIZES=64"
  "iso|FAIL:U3-S6|+USB3_NOHUB +USB3_SIZES=64"
  "rst|PASS|+USB3_SIZES=64|controls,bulk_out,bulk_in,hot_resets,warm_resets"
  "rst|FAIL:U3-X9|+FAULT=11 +USB3_SIZES=64"
  "rst|FAIL:U3-P10|+USB3_WARMSHORT +USB3_SIZES=64"
  "rst|FAIL:U3-T4|+FAULT=12 +USB3_SIZES=64"
  "rst|FAIL:U3-P11|+FAULT=13 +USB3_SIZES=64"
  "rstu|PASS|+USB3_WARMUX=3 +USB3_SIZES=64|controls,bulk_out,bulk_in,hot_resets,warm_resets,u3_entries"
  "rstu|FAIL:U3-P11|+USB3_WARMUX=3 +FAULT=13 +USB3_SIZES=64"
  "rstu|FAIL:U3-P10|+USB3_WARMUX=3 +USB3_WARMSHORT +USB3_SIZES=64"
  "g2|PASS|+USB3_SIZES=64,300|$NEED2"
  "g2|FAIL:U3-D1|+FAULT=51 +USB3_SIZES=64"
  "g2|FAIL:U3-K1|+FAULT=1 +USB3_SIZES=64"
  "g2|FAIL:U3-L5|+FAULT=2 +USB3_SIZES=64"
  "g2|FAIL:U3-L1|+FAULT=3 +USB3_SIZES=64"
  "g2|FAIL:U3-P4|+FAULT=4 +USB3_SIZES=64"
  "g2|FAIL:U3-T1|+FAULT=5 +USB3_SIZES=64"
  "g2|FAIL:U3-L3|+FAULT=20 +USB3_SIZES=64"
  "g2|FAIL:U3-X1|+FAULT=22 +USB3_SIZES=64"
  "g2|FAIL:U3-G6|+FAULT=23 +USB3_SIZES=64"
  "g2|FAIL:U3-G7|+FAULT=24 +USB3_SIZES=64"
  "g2|FAIL:U3-G9|+FAULT=26 +USB3_SIZES=64"
  "g2|FAIL:U3-PIPE-9|+FAULT=27 +USB3_SIZES=64"
  "g2|FAIL:U3-PIPE-10|+FAULT=28 +USB3_SIZES=64"
  "g2|FAIL:U3-PIPE-11|+USB3_PHYFAULT=1 +USB3_SIZES=64"
  "g2|PASS|+USB3_POLARITY=1 +USB3_SIZES=64|$NEED2,pol"
  "g2|FAIL:U3-PIPE-12|+FAULT=67 +USB3_POLARITY=1 +USB3_SIZES=64"
  "g2|PASS|+USB3_BHERR=1 +USB3_SIZES=64|$NEED2"
  "g2|PASS|+USB3_BHERR=3 +USB3_SIZES=64|$NEED2,recoveries"
  "g2|FAIL:U3-PIPE-13|+FAULT=68 +USB3_BHERR=1 +USB3_SIZES=64"
  "g2|FAIL:U3-PIPE-13|+FAULT=69 +USB3_BHERR=3 +USB3_SIZES=64"
  "g2|PASS|+USB3_NOSCR +USB3_SIZES=64,300|$NEED2,scr_off"
  "g2|FAIL:U3-G10|+USB3_NOSCR +FAULT=79 +USB3_SIZES=64"
  "g2|FAIL:U3-P1|+FAULT=75 +USB3_SIZES=64"
  "g2|FAIL:U3-P1|+FAULT=77 +USB3_SIZES=64"
  "g2|FAIL:U3-N1|+FAULT=30 +USB3_SIZES=64"
  "g2|FAIL:U3-N2|+FAULT=31 +USB3_SIZES=64"
  "g2|FAIL:U3-N3|+FAULT=32 +USB3_HOSTDELAY=60000 +USB3_SIZES=64"
  "g2|FAIL:U3-N4|+FAULT=33 +USB3_SIZES=64"
  "g2|FAIL:U3-N5|+FAULT=34 +USB3_SIZES=64"
  "g2|FAIL:U3-N6|+FAULT=35 +USB3_SIZES=64"
  "g2|FAIL:U3-N7|+PCLK_FIXED +USB3_SIZES=64"
  "g1f|PASS|+USB3_SIZES=64,300|$NEED1"
  "comp|PASS|+USB3_COMPLIANCE|comp_pats>=9"
  "comp|FAIL:U3-T5|+USB3_COMPLIANCE +FAULT=40"
  "comp|FAIL:U3-Q3|+USB3_COMPLIANCE +FAULT=42"
  "comp|FAIL:U3-Q1|+USB3_COMPLIANCE +FAULT=43"
  "comp|FAIL:U3-Q2|+USB3_COMPLIANCE +FAULT=44"
  "comp|FAIL:U3-Q2|+USB3_COMPLIANCE +FAULT=45"
  "g2comp|PASS|+USB3_COMPLIANCE|comp_pats>=17"
  "g2comp|FAIL:U3-T5|+USB3_COMPLIANCE +FAULT=40"
  "g2comp|FAIL:U3-Q3|+USB3_COMPLIANCE +FAULT=42"
  "g2comp|FAIL:U3-Q1|+USB3_COMPLIANCE +FAULT=43"
  "g2comp|FAIL:U3-Q2|+USB3_COMPLIANCE +FAULT=44"
  "g2comp|FAIL:U3-Q2|+USB3_COMPLIANCE +FAULT=45"
  "g2comp|FAIL:U3-Q1|+USB3_COMPLIANCE +FAULT=71"
  "g2comp|FAIL:U3-Q2|+USB3_COMPLIANCE +FAULT=72"
  "g2comp|FAIL:U3-Q1|+USB3_COMPLIANCE +FAULT=73"
  "g2comp|FAIL:U3-Q1|+USB3_COMPLIANCE +USB3_PHYFAULT=5"
  "acto|PASS|+FAULT=47 +USB3_SIZES=64|$NEED,train_dev>=2"
  "acto|FAIL:U3-T6|+FAULT=48 +USB3_SIZES=64"
  "g2acto|PASS|+FAULT=47 +USB3_SIZES=64|$NEED2,train_dev>=2"
  "g2acto|FAIL:U3-T6|+FAULT=48 +USB3_SIZES=64"
  "ssfb|PASS|+USB3_SIZES=64,300|$NEED,scd_dev"
  "g2dpm|PASS|+USB3_SIZES=64,300|controls,bulk_out,bulk_in,u1_entries,u2_entries,u3_entries,dev_ux_entries,dev_exits,notifs,neg,gen2"
  "g2dpm|FAIL:U3-P8|+FAULT=6 +USB3_SIZES=64"
  "g2dpm|FAIL:U3-P9|+FAULT=7 +USB3_SIZES=64"
  "g2dpm|FAIL:U3-P4|+FAULT=8 +USB3_SIZES=64"
  "g2dpm|FAIL:U3-X8|+FAULT=9 +USB3_SIZES=64 +USB3_NOWAKE_ENABLE"
  "g2dpm|FAIL:U3-P2|+FAULT=10 +USB3_SIZES=64"
  "g2dpm|FAIL:U3-X10|+USB3_HOSTFAULT +USB3_SIZES=64"
  "g2dpm|FAIL:U3-P12|+FAULT=14 +USB3_SIZES=64"
  "g2iso|PASS|+USB3_SIZES=64|controls,bulk_out,bulk_in,streams,iso_intervals,iso_out,streams_out,so_retries,so_bursts,neg,gen2"
  "g2iso|FAIL:U3-I1|+FAULT=15 +USB3_SIZES=64"
  "g2iso|FAIL:U3-I2|+USB3_ISOFAULT +USB3_SIZES=64"
  "g2iso|FAIL:U3-I3|+FAULT=16 +USB3_SIZES=64"
  "g2iso|FAIL:U3-I4|+FAULT=17 +USB3_SIZES=64"
  "g2iso|FAIL:U3-S1|+FAULT=18 +USB3_SIZES=64"
  "g2iso|FAIL:U3-S2|+FAULT=19 +USB3_SIZES=64"
  "g2iso|FAIL:U3-S3|+USB3_STREAMFAULT +USB3_SIZES=64"
  "g2iso|FAIL:U3-I5|+USB3_ISOOUTFAULT=1 +USB3_SIZES=64"
  "g2iso|FAIL:U3-I6|+USB3_ISOOUTFAULT=2 +USB3_SIZES=64"
  "g2iso|FAIL:U3-I7|+FAULT=50 +USB3_SIZES=64"
  "g2iso|FAIL:U3-S4|+FAULT=55 +USB3_SIZES=64"
  "g2iso|FAIL:U3-S5|+FAULT=56 +USB3_SIZES=64"
  "g2iso|FAIL:U3-S6|+USB3_NOHUB +USB3_SIZES=64"
  "g2full|PASS|+USB3_SIZES=64|$NEED2"
  "nb|PASS|+USB3_DNHOLD=3000 +USB3_SIZES=64|$NEED,notifs"
  "nb|FAIL:U3-L4|+FAULT=36 +USB3_DNHOLD=3000 +USB3_SIZES=64"
  "g2nb|PASS|+USB3_DNHOLD=3000 +USB3_SIZES=64|$NEED2,notifs"
  "g2nb|FAIL:U3-L4|+FAULT=36 +USB3_DNHOLD=3000 +USB3_SIZES=64"
  "g2rst|PASS|+USB3_SIZES=64|controls,bulk_out,bulk_in,itps,hp_tx,hp_rx,neg,gen2,hot_resets,warm_resets"
  "g2rst|FAIL:U3-X9|+FAULT=11 +USB3_SIZES=64"
  "g2rst|FAIL:U3-T4|+FAULT=12 +USB3_SIZES=64"
  "g2rst|FAIL:U3-P11|+FAULT=76 +USB3_SIZES=64"
  "g2rst|FAIL:U3-P10|+USB3_WARMSHORT +USB3_SIZES=64"
  "x2neg1|PASS|+USB3_SIZES=64,300|$NEED1"
  "x2neg2|PASS|+USB3_SIZES=64,300|$NEED1"
  "x2|PASS|+USB3_SIZES=64,300|$NEED1,x2"
  "x2f|PASS|+USB3_SIZES=64,300|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen1,x2"
  "x2f|PASS|+USB3_LANESKEW=3 +USB3_SIZES=64|controls,bulk_out,bulk_in,hp_tx,hp_rx,neg,gen1,x2"
  "x2f|FAIL:U3-W1|+USB3_LANESKEW=4 +USB3_SIZES=64"
  "x2f|FAIL:U3-W2|+FAULT=59 +USB3_SIZES=64"
  "x2f|FAIL:U3-W3|+FAULT=60 +USB3_SIZES=64"
  "x2f|FAIL:U3-W4|+FAULT=61 +USB3_SIZES=64"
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
