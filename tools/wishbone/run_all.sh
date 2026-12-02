#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every Wishbone end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/wishbone/run_all.sh [name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/obus/wb-out), CPUS (default 3, also used for the run), RUN_TIMEOUT,
#      OBUS_TARGET_ROOT / OBUS_TARGET_PREFIX / TMPDIR / CARC / CARC_SRC (see build.sh).
# A clean run passes when "WB E2E PASS" is present, no VIOLATION / SCOREBOARD / "WB E2E FAIL" line is, and the NEED pattern (the monitor's
# CLEAN line shows the traffic the configuration is meant to exercise) is. A fault run passes only when "WB E2E FAIL" is present,
# "WB E2E PASS" is absent AND the defect's own rule ID / scoreboard line is in the log; a timeout line is never a catch. A fault run is
# either its clean twin built again with --bug N (RTL defects), or the twin's binary plus +WB_FAULT=n (Master pin faults).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/obus/wb-out}
RUN_TIMEOUT=${RUN_TIMEOUT:-300}
CPUS=${CPUS:-3}
export OBUS_TARGET_PREFIX=${OBUS_TARGET_PREFIX:-obus-wb}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/obus/tmp}
mkdir -p "$OUT_ROOT" "$TMPDIR"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

ERRW="--err-lo 64 --err-hi 80 --set mst.ERR_LO=64 --set mst.ERR_HI=80"
STD="--topology mem --wait-max 3 --no-rty $ERRW --set mst.N_CYCLES=300"
PIPE="--topology mem --pipelined --wait-max 3 --depth 4 --no-rty $ERRW --set mst.N_CYCLES=300"
NEED_BURST='burst_beats=[1-9][0-9]* anticipated=[1-9][0-9]*'
NEED_PIPE='max_outstanding=[2-9]'

# name ; PASS or FAIL:<extended regex of the defect's own signature> ; NEED regex of a PASS log ; gen_shell.py options (or twin:<name>) ; plusargs
CONFIGS=(
  "std_mem32;PASS;$NEED_BURST;$STD;"
  "std_mem32_comb;PASS;errors=[1-9];--topology mem --wait-max 0 --no-anticipate --no-rty $ERRW --set mst.N_CYCLES=300 --set mst.BURST_PCT=0;"
  "std_mem8;PASS;wait_cycles=[1-9];--topology mem --data-bytes 1 --wait-max 2 --no-rty --set mst.N_CYCLES=300 --set mst.SEED=5;"
  "std_mem64;PASS;$NEED_BURST;--topology mem --data-bytes 8 --wait-max 2 --no-rty --set mst.N_CYCLES=300 --set mst.SEED=9;"
  "pipe_mem32;PASS;$NEED_PIPE;$PIPE;"
  "pipe_mem16;PASS;$NEED_PIPE;--topology mem --pipelined --data-bytes 2 --wait-max 2 --depth 8 --no-rty --set mst.N_CYCLES=300 --set mst.MAX_OUT=8 --set mst.SEED=3;"
  "model_std;PASS;$NEED_BURST;--topology model --set mst.N_CYCLES=300 --set slv.RTY_PCT=4 --set slv.ERR_LO=64 --set slv.ERR_HI=80 --set mst.ERR_LO=64 --set mst.ERR_HI=80;"
  "model_pipe;PASS;$NEED_PIPE;--topology model --pipelined --set mst.N_CYCLES=300 --set slv.DEPTH=8 --set mst.MAX_OUT=8;"
  "model_tags;PASS;writes=;--topology model --tga 4 --tgd 8 --tgc 2 --set mst.N_CYCLES=200;"
  "ic_shared;PASS;WB-IC-MON.*CLEAN.*locked_cycles=[1-9][0-9]* handovers=[1-9][0-9]*;--topology ic_shared --slice 1;"
  "ic_shared_prio;PASS;WB-IC-MON.*CLEAN.*locked_cycles=[1-9][0-9]*;--topology ic_shared --no-rr --slice 1 --set mst0.SEED=9;"
  "ic_xbar;PASS;WB-IC-MON.*CLEAN.*parallel_cycles=[1-9][0-9]*;--topology ic_xbar --slice 1;"
  "ic_shared_rtl;PASS;WB-IC-MON.*CLEAN.*locked_cycles=[1-9][0-9]* handovers=[1-9][0-9]*;--topology ic_shared_rtl --slice 1;"
  "ic_xbar_rtl;PASS;WB-IC-MON.*CLEAN.*parallel_cycles=[1-9][0-9]*;--topology ic_xbar_rtl --slice 1;"
  "ic_xbar_rtl_prio;PASS;WB-IC-MON.*CLEAN.*parallel_cycles=[1-9][0-9]*;--topology ic_xbar_rtl --no-rr --slice 1 --set mst0.SEED=9;"
  "bug_ic_lock_no_cyc;FAIL:WB-IC-MON.*VIOLATION WB LCK-1;;twin:ic_shared;+WB_FAULT=5"
  "bug_ic_steal_lock;FAIL:WB-IC-MON.*VIOLATION WB ARB-1;;twin:ic_shared;+IC_FAULT=1"
  "bug_ic_term_to_waiter;FAIL:WB-IC-MON.*VIOLATION WB ARB-2;;twin:ic_shared;+IC_FAULT=2"
  "bug_ic_route;FAIL:WB-IC-MON.*VIOLATION WB ARB-3;;twin:ic_xbar;+IC_FAULT=3"
  "bug_ic_double_grant;FAIL:WB-IC-MON.*VIOLATION WB ARB-4;;twin:ic_shared;+IC_FAULT=4"
  "bug_ic_rtl_steal_lock;FAIL:WB-IC-MON.*VIOLATION WB ARB-1;;--topology ic_shared_rtl --slice 1 --bug 1;"
  "bug_ic_rtl_double_grant;FAIL:WB-IC-MON.*VIOLATION WB ARB-4;;--topology ic_shared_rtl --slice 1 --bug 2;"
  "bug_ic_xbar_rtl_steal_lock;FAIL:WB-IC-MON.*VIOLATION WB ARB-1;;--topology ic_xbar_rtl --slice 1 --bug 1;"
  "bug_ic_xbar_rtl_term_to_waiter;FAIL:WB-IC-MON.*VIOLATION WB ARB-2;;--topology ic_xbar_rtl --slice 1 --bug 4;"
  "bug_ic_xbar_rtl_route;FAIL:WB-IC-MON.*VIOLATION WB ARB-3;;--topology ic_xbar_rtl --slice 1 --bug 3;"
  "bug_ic_xbar_rtl_double_grant;FAIL:WB-IC-MON.*VIOLATION WB ARB-4;;--topology ic_xbar_rtl --slice 1 --bug 2;"
  "bug_ack_no_stb;FAIL:WB-MON.*VIOLATION WB TM-2;;--topology mem --bug 1 --wait-max 3 --no-rty $ERRW --set mst.N_CYCLES=300;"
  "bug_ack_and_err;FAIL:WB-MON.*VIOLATION WB TM-1;;--topology mem --bug 2 --wait-max 3 --no-rty $ERRW --set mst.N_CYCLES=300;"
  "bug_sel_ignored;FAIL:SCOREBOARD.*read adr .* got .* expected;;--topology mem --bug 3 --wait-max 3 --no-rty $ERRW --set mst.N_CYCLES=300;"
  "bug_extra_ack;FAIL:WB-MON.*VIOLATION WB PIPE-2;;--topology mem --pipelined --bug 4 --wait-max 3 --depth 4 --no-rty $ERRW --set mst.N_CYCLES=300;"
  "bug_x_rdata;FAIL:WB-MON.*VIOLATION WB X-4;;--topology mem --bug 5 --wait-max 3 --no-rty --set mst.N_CYCLES=300;"
  "bug_stb_drop;FAIL:WB-MON.*VIOLATION WB STB-1;;twin:std_mem32;+WB_FAULT=1"
  "bug_reserved_cti;FAIL:WB-MON.*VIOLATION WB CTI-1;;twin:std_mem32;+WB_FAULT=2"
  "bug_burst_adr;FAIL:WB-MON.*VIOLATION WB CTI-3;;twin:std_mem32;+WB_FAULT=3"
  "bug_adr_change;FAIL:WB-MON.*VIOLATION WB STB-2;;twin:std_mem32;+WB_FAULT=4"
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
       if ! "$HERE/tools/wishbone/build.sh" "$name" "$out" $opts > "$out.build.log" 2>&1; then
         echo "BUILD FAILED  $name (see $out.build.log)" | tee -a "$SUMMARY"; rc=1; continue
       fi
       exe="$out/obj/Vtb" ;;
  esac
  # shellcheck disable=SC2086
  taskset -c "$CPUS" prlimit --as=8589934592 timeout "$RUN_TIMEOUT" "$exe" $plus > "$out.run.log" 2>&1
  if [ "$expect" = PASS ]; then
    if grep -qE "^WB (IC )?E2E PASS" "$out.run.log" && ! grep -qE "VIOLATION|SCOREBOARD|WB (IC )?E2E FAIL" "$out.run.log" && grep -qE "$need" "$out.run.log"; then
      echo "ok   $name: $(grep -m1 'WB-MON.*CLEAN' "$out.run.log" | cut -c1-200)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: expected PASS with /$need/ (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  else
    pat=${expect#FAIL:}
    if grep -qE "^WB (IC )?E2E FAIL" "$out.run.log" && ! grep -qE "^WB (IC )?E2E PASS" "$out.run.log" && grep -qE "$pat" "$out.run.log" && ! grep -q "timeout, no completion" "$out.run.log"; then
      echo "ok   $name: fault caught ($pat): $(grep -m1 -E "$pat" "$out.run.log" | cut -c1-170)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: the injected fault was NOT caught by '$pat' (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  fi
done
exit $rc
