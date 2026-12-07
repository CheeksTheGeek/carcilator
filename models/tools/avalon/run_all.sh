#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every Avalon end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/avalon/run_all.sh [name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/obus/av-out), CPUS (default 3, also used for the run), RUN_TIMEOUT,
#      OBUS_TARGET_ROOT / OBUS_TARGET_PREFIX / TMPDIR / CARC / CARC_SRC (see build.sh).
# A clean run passes when "AV E2E PASS" is present, no VIOLATION / SCOREBOARD / "AV E2E FAIL" line is, and the NEED pattern (the monitor's
# CLEAN line shows the traffic the configuration is meant to exercise) is. A fault run passes only when "AV E2E FAIL" is present,
# "AV E2E PASS" is absent AND the defect's own rule ID / scoreboard line is in the log; a timeout line is never a catch. A fault run is
# either its clean twin built again with --bug N (RTL defects), or the twin's binary plus +AV_FAULT=n (Host / Source pin faults).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/obus/av-out}
RUN_TIMEOUT=${RUN_TIMEOUT:-300}
CPUS=${CPUS:-3}
export OBUS_TARGET_PREFIX=${OBUS_TARGET_PREFIX:-obus-av}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/obus/tmp}
mkdir -p "$OUT_ROOT" "$TMPDIR"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

ERRW="--err-lo 64 --err-hi 80 --set host.ERR_LO=64 --set host.ERR_HI=80 --set agent.ERR_LO=64 --set agent.ERR_HI=80"
BURST="--burst-bits 5 --wrv --response --beginburst"
MM_RTL="--topology mm_mem $BURST $ERRW --set host.N_OPS=300"
MM_MODEL="--topology mm_model --burst-bits 5 --wrv --response --beginburst $ERRW --set host.N_OPS=300"
NEED_BURST='bursts=[1-9][0-9]* .*write_responses=[1-9][0-9]*'
NEED_ERR='errors=[1-9]'
ST_RTL="--topology st_fifo --set src.N_PACKETS=150 --set snk.N_PACKETS=150"
NEED_ST='packets=[1-9][0-9]* '

# name ; PASS or FAIL:<extended regex of the defect's own signature> ; NEED regex of a PASS log ; gen_shell.py options (or twin:<name>) ; plusargs
CONFIGS=(
  "mm_rtl_single;PASS;reads=[1-9][0-9]* writes=[1-9][0-9]*;--topology mm_mem --lat-max 4 --wait-pct 8 --set host.N_OPS=300;"
  "mm_rtl_burst;PASS;$NEED_BURST;$MM_RTL;"
  "mm_rtl_const;PASS;$NEED_BURST;--topology mm_mem --burst-bits 4 --wrv --response --beginburst --constant-burst --burst-boundary --set host.N_OPS=300 --set host.SEED=7;"
  "mm_rtl_64;PASS;$NEED_BURST;--topology mm_mem --data-bytes 8 --burst-bits 4 --wrv --response --set host.N_OPS=300 --set host.SEED=3;"
  "mm_model_pipe;PASS;max_pending_reads=[2-9];$MM_MODEL --max-pending-reads 6 --set host.N_OPS=400;"
  "mm_model_allow;PASS;allowance_transfers=[1-9][0-9]*;$MM_MODEL --allowance 2 --set host.VALID_PCT=100 --set host.PAUSE_PCT=0 --set agent.WAIT_PCT=40;"
  "mm_model_fixed;PASS;reads=[1-9][0-9]* writes=[1-9][0-9]*;--topology mm_model --fixed-latency 2 --set host.N_OPS=300;"
  "mm_model_minlat;PASS;$NEED_BURST;$MM_MODEL --min-resp-latency 3 --set host.N_OPS=300;"
  "mm_model_lock;PASS;reads=[1-9][0-9]* writes=[1-9][0-9]*;--topology mm_model --lock --wrv --response --max-pending-reads 2 --set host.RMW_PCT=30 --set host.N_OPS=300;"
  "mm_pipe_rd;PASS;max_pending=[2-9];--topology mm_pipe --burst-bits 5 --max-pending-reads 6 --pipe-lat 3 --set host.N_OPS=400 --set host.VALID_PCT=100 --set host.PAUSE_PCT=0;"
  "mm_pipe_allow;PASS;allowance_beats=[1-9][0-9]*;--topology mm_pipe --burst-bits 5 --allowance 2 --max-pending-reads 4 --wait-pct 8 --set host.N_OPS=400 --set host.VALID_PCT=100 --set host.PAUSE_PCT=0;"
  "mm_pipe_allow3_64;PASS;allowance_beats=[1-9][0-9]*;--topology mm_pipe --data-bytes 8 --burst-bits 4 --allowance 3 --max-pending-reads 3 --wait-pct 10 --set host.N_OPS=300 --set host.VALID_PCT=100 --set host.PAUSE_PCT=0 --set host.SEED=5;"
  "mm_pipe_fixed;PASS;reads=[1-9][0-9]* writes=[1-9][0-9]*;--topology mm_pipe --fixed-latency 3 --set host.N_OPS=300;"
  "mm_pipe_linewrap;PASS;max_pending=[2-9];--topology mm_pipe --burst-bits 5 --linewrap --max-pending-reads 5 --set host.N_OPS=400 --set host.BURST_PCT=70;"
  "bug_pipe_nowrap;FAIL:AV-HOST.*SCOREBOARD;;--topology mm_pipe --burst-bits 5 --linewrap --max-pending-reads 5 --bug 4 --set host.N_OPS=400 --set host.BURST_PCT=70;"
  "bug_pipe_extra_beat;FAIL:AV-MON.*VIOLATION AVM RD-2;;--topology mm_pipe --burst-bits 5 --max-pending-reads 6 --bug 1;"
  "bug_pipe_allowance;FAIL:AV-HOST.*SCOREBOARD;;--topology mm_pipe --burst-bits 5 --allowance 2 --max-pending-reads 4 --wait-pct 8 --bug 2 --set host.VALID_PCT=100 --set host.PAUSE_PCT=0;"
  "bug_pipe_fixed_late;FAIL:AV-HOST.*SCOREBOARD|AV-MON.*VIOLATION AVM;;--topology mm_pipe --fixed-latency 3 --bug 3 --set host.N_OPS=300;"
  "cr_model;PASS;AVCR-MON.*CLEAN.*starved_cycles=[1-9];--topology cr_model --max-credit 6 --pop-pct 25 --return-pct 20;"
  "cr_rtl;PASS;AVCR-MON.*CLEAN.*max_outstanding=[1-9];--topology cr_rtl --symbols 4 --max-credit 8 --ready-pct 40 --return-pct 10;"
  "cr_rtl_small;PASS;AVCR-MON.*CLEAN.*starved_cycles=[1-9];--topology cr_rtl --symbols 8 --max-credit 2 --ready-pct 70 --set src.SEED=5;"
  "cr_rtl_nopkt;PASS;AVCR-MON.*CLEAN.*beats=[1-9];--topology cr_rtl --symbols 4 --max-credit 5 --no-packets --set src.N_PACKETS=100 --set snk.N_PACKETS=100;"
  "bug_cr_valid_no_credit;FAIL:AVCR-MON.*VIOLATION AVCR CR-1;;twin:cr_model;+CR_FAULT=1"
  "bug_cr_return_no_credit;FAIL:AVCR-MON.*VIOLATION AVCR CR-4;;twin:cr_model;+CR_FAULT=2"
  "bug_cr_credit_range;FAIL:AVCR-MON.*VIOLATION AVCR CR-5;;twin:cr_model;+CR_FAULT=3"
  "bug_cr_update_with_data;FAIL:AVCR-MON.*VIOLATION AVCR CR-3;;twin:cr_model;+CR_FAULT=4"
  "bug_cr_rtl_x_credit;FAIL:AVCR-MON.*VIOLATION AVCR CR-6;;--topology cr_rtl --bug 3;"
  "bug_cr_rtl_update_with_data;FAIL:AVCR-MON.*VIOLATION AVCR CR-3;;--topology cr_rtl --bug 4;"
  "bug_cr_rtl_overgrant;FAIL:AVCR-MON.*VIOLATION AVCR CR-2;;--topology cr_rtl --bug 1;"
  "bug_cr_rtl_leak;FAIL:AVCR-MON.*VIOLATION AVCR CSYS-1;;--topology cr_rtl --bug 2 --max-credit 4 --cr-timeout 400;"
  "bug_rd_excess;FAIL:AV-MON.*VIOLATION AVM RD-1;;$MM_RTL --bug 1;"
  "bug_reserved_resp;FAIL:AV-MON.*VIOLATION AVM RSP-2;;$MM_RTL --bug 2;"
  "bug_early_wrv;FAIL:AV-MON.*VIOLATION AVM WRV-2;;$MM_RTL --bug 3;"
  "bug_x_rdata;FAIL:AV-MON.*VIOLATION AVM X-3;;$MM_RTL --bug 4;"
  "bug_be_ignored;FAIL:SCOREBOARD.*(data|lane);;$MM_RTL --bug 5;"
  "bug_hold_addr;FAIL:AV-MON.*VIOLATION AVM WR-1;;twin:mm_rtl_burst;+AV_FAULT=1"
  "bug_cmd_drop;FAIL:AV-MON.*VIOLATION AVM WR-2;;twin:mm_rtl_burst;+AV_FAULT=2"
  "bug_burstcount_zero;FAIL:AV-MON.*VIOLATION AVM BC-1;;twin:mm_rtl_burst;+AV_FAULT=3"
  "bug_be_gap;FAIL:AV-MON.*VIOLATION AVM BE-1;;twin:mm_rtl_burst;+AV_FAULT=4"
  "bug_begin_held;FAIL:AV-MON.*VIOLATION AVM BB-1;;twin:mm_rtl_burst;+AV_FAULT=5"
  "st_rtl_rl0;PASS;$NEED_ST.*empty_beats=[1-9];$ST_RTL --symbols 4 --channel-bits 3 --max-channel 5 --error-bits 2;"
  "st_rtl_ra2;PASS;allowance_transfers=[1-9][0-9]*;$ST_RTL --symbols 8 --ready-allowance 2 --set snk.READY_PCT=40 --set src.VALID_PCT=100;"
  "st_rtl_rl2;PASS;$NEED_ST;$ST_RTL --symbols 8 --ready-latency 2 --ready-allowance 2 --channel-bits 2 --max-channel 3;"
  "st_rtl_rl1_s1;PASS;$NEED_ST;$ST_RTL --symbols 1 --ready-latency 1 --ready-allowance 3 --set src.SEED=4;"
  "st_model_rl3;PASS;$NEED_ST;--topology st_model --symbols 4 --ready-latency 3 --ready-allowance 5 --channel-bits 3 --max-channel 6 --error-bits 3 --set src.N_PACKETS=150 --set snk.N_PACKETS=150;"
  "st_model_nobp;PASS;$NEED_ST;--topology st_model --symbols 4 --no-ready --set src.N_PACKETS=100 --set snk.N_PACKETS=100;"
  "st_model_nopkt;PASS;transfers=[1-9];--topology st_model --symbols 4 --no-packets --ready-latency 1 --ready-allowance 2 --set src.N_PACKETS=100 --set snk.N_PACKETS=100;"
  "st_model_s6;PASS;$NEED_ST;--topology st_model --symbols 6 --set src.N_PACKETS=100 --set snk.N_PACKETS=100;"
  "bug_st_eop_lost;FAIL:AVST-MON.*VIOLATION AVST PK-[12];;$ST_RTL --symbols 4 --bug 1;"
  "bug_st_data;FAIL:AVST-SNK.*SCOREBOARD.*data;;$ST_RTL --symbols 4 --bug 2;"
  "bug_st_dup_sop;FAIL:AVST-MON.*VIOLATION AVST PK-1;;twin:st_rtl_rl0;+AV_FAULT=1"
  "bug_st_empty;FAIL:AVST-MON.*VIOLATION AVST PK-3;;twin:st_model_s6;+AV_FAULT=2"
  "bug_st_ignore_ready;FAIL:AVST-MON.*VIOLATION AVST ST-1;;twin:st_rtl_rl2;+AV_FAULT=3"
  "bug_st_channel;FAIL:AVST-MON.*VIOLATION AVST CH-1;;twin:st_rtl_rl0;+AV_FAULT=4"
)

rc=0
for c in "${CONFIGS[@]}"; do
  IFS=';' read -r name expect need opts plus <<< "$c"
  if [ $# -gt 0 ]; then case " $* " in *" $name "*) ;; *) continue ;; esac; fi
  out="$OUT_ROOT/$name"
  case "$opts" in
    twin:*) twin=${opts#twin:}; exe="$OUT_ROOT/$twin/obj/Vtb"
            [ -x "$exe" ] || { echo "FAIL $name: its twin $twin is not built (list it first)" | tee -a "$SUMMARY"; rc=1; continue; } ;;
    *) # shellcheck disable=SC2086
       if ! "$HERE/tools/avalon/build.sh" "$name" "$out" $opts > "$out.build.log" 2>&1; then
         echo "BUILD FAILED  $name (see $out.build.log)" | tee -a "$SUMMARY"; rc=1; continue
       fi
       exe="$out/obj/Vtb" ;;
  esac
  # shellcheck disable=SC2086
  taskset -c "$CPUS" prlimit --as=8589934592 timeout "$RUN_TIMEOUT" "$exe" $plus > "$out.run.log" 2>&1
  if [ "$expect" = PASS ]; then
    if grep -q "^AV E2E PASS" "$out.run.log" && ! grep -q "VIOLATION\|SCOREBOARD\|AV E2E FAIL" "$out.run.log" && grep -qE "$need" "$out.run.log"; then
      echo "ok   $name: $(grep -m1 -E '(AV|AVST)-MON.*CLEAN' "$out.run.log" | cut -c1-200)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: expected PASS with /$need/ (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  else
    pat=${expect#FAIL:}
    if grep -q "^AV E2E FAIL" "$out.run.log" && ! grep -q "^AV E2E PASS" "$out.run.log" && grep -qE "$pat" "$out.run.log" && ! grep -q "timeout, no completion" "$out.run.log"; then
      echo "ok   $name: fault caught ($pat): $(grep -m1 -E "$pat" "$out.run.log" | cut -c1-170)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: the injected fault was NOT caught by '$pat' (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  fi
done
exit $rc
