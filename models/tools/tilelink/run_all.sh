#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every TileLink end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/tilelink/run_all.sh [name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/obus/tl-out), CPUS (default 3, also used for the run), RUN_TIMEOUT,
#      OBUS_TARGET_ROOT / OBUS_TARGET_PREFIX / TMPDIR / CARC / CARC_SRC (see build.sh).
# A clean run passes when "TL E2E PASS" is present, no VIOLATION / SCOREBOARD / "TL E2E FAIL" line is, and the NEED pattern (the monitor's
# CLEAN line shows the traffic the configuration is meant to exercise) is. A fault run passes only when "TL E2E FAIL" is present,
# "TL E2E PASS" is absent AND the defect's own rule ID / scoreboard line is in the log; a timeout line is never a catch. A fault run is
# either its clean twin built again with --bug N (RTL defects), or the twin's binary plus +TL_FAULT=n / +TL_HFAULT=n / +TL_CFAULT=n / +TL_XFAULT=n (Master / hub / client / crossbar faults).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/obus/tl-out}
RUN_TIMEOUT=${RUN_TIMEOUT:-300}
CPUS=${CPUS:-3}
export OBUS_TARGET_PREFIX=${OBUS_TARGET_PREFIX:-obus-tl}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/obus/tmp}
mkdir -p "$OUT_ROOT" "$TMPDIR"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

DENY="--deny-lo 1024 --deny-hi 1280 --corrupt-lo 2048 --corrupt-hi 2304"
COH="--topology coh_model --n-cached 3 --n-lines 4 --data-bytes 16 --n-ops 300"
COH_RTL="--topology coh_rtl --n-cached 2 --n-rtl 1 --n-lines 4 --data-bytes 16 --n-ops 300"
NEED_COH='probes=[1-9][0-9]* probe_ack_data=[1-9][0-9]*'
NEED_XBU='matched\(A,B,C,D,E\)=\[[1-9][0-9]*, 0, 0, [1-9][0-9]*, 0\] decode_errors=[1-9]'
NEED_XB='matched\(A,B,C,D,E\)=\[[1-9][0-9]*, 0, 0, [1-9]'
NEED_HIER='matched\(A,B,C,D,E\)=\[[1-9][0-9]*, [1-9][0-9]*, [1-9][0-9]*, [1-9][0-9]*, [1-9]'
NEED_UNC='accesses=[1-9][0-9]* probed_for_access=[1-9][0-9]* forwards=[1-9]'
NEED_FWD='forwards=[1-9][0-9]* forward_fallbacks=[0-9]+ hints=[1-9][0-9]* fwd_ops=\[[1-9][0-9]*, [1-9][0-9]*, [1-9][0-9]*, [1-9][0-9]*, [1-9][0-9]*, [1-9]'

# name ; PASS or FAIL:<extended regex of the defect's own signature> ; NEED regex of a PASS log ; gen_shell.py options (or twin:<name>) ; plusargs
CONFIGS=(
  "ul_mem32;PASS;gets=[1-9][0-9]* put_full=[1-9];--topology ul_mem --data-bytes 4 --wait-max 3 --set mst.N_OPS=300;"
  "ul_mem64;PASS;gets=[1-9][0-9]* put_full=[1-9];--topology ul_mem --data-bytes 8 --wait-max 2 --set mst.N_OPS=300 --set mst.SEED=5;"
  "uh_mem64;PASS;arith=[1-9][0-9]* logic=[1-9][0-9]* intents=[1-9][0-9]* bursts=[1-9][0-9]*;--topology uh_mem --data-bytes 8 --wait-max 3 --set mst.N_OPS=400;"
  "uh_mem16;PASS;bursts=[1-9][0-9]*;--topology uh_mem --data-bytes 16 --wait-max 1 --set mst.N_OPS=400 --set mst.SEED=9;"
  "ul_model;PASS;out_of_order=[1-9][0-9]*;--topology ul_model --data-bytes 4 --set mst.N_OPS=500 --set mst.MAX_OUT=12;"
  "uh_model;PASS;denied=[1-9][0-9]* corrupt=[1-9][0-9]*;--topology uh_model --data-bytes 8 $DENY --set mst.N_OPS=600 --set mst.MAX_OUT=12;"
  "coh_model3;PASS;$NEED_COH;$COH;"
  "coh_model_hot;PASS;$NEED_COH;--topology coh_model --n-cached 4 --n-lines 2 --data-bytes 32 --n-ops 400 --set cache.ISSUE_PCT=80;"
  "coh_rtl1;PASS;tap_writebacks=[1-9][0-9]* tap_grants_checked=[1-9][0-9]*;$COH_RTL;"
  "coh_rtl2;PASS;$NEED_COH;--topology coh_rtl --n-cached 1 --n-rtl 2 --n-lines 4 --data-bytes 64 --n-ops 300;"
  "xbar_ul32;PASS;$NEED_XB;--topology xbar_ul --data-bytes 4 --n-masters 2 --n-slaves 2 --n-ops 300;"
  "xbar_uh64;PASS;$NEED_XB;--topology xbar_uh --data-bytes 8 --n-masters 3 --n-slaves 3 --n-ops 300;"
  "xbar_unmapped;PASS;$NEED_XBU;--topology xbar_uh --data-bytes 8 --n-masters 3 --n-slaves 2 --n-ops 300 --unmapped --seed 3;"
  "xbar_uh128;PASS;$NEED_XB;--topology xbar_uh --data-bytes 16 --n-masters 4 --n-slaves 2 --n-ops 300 --seed 5;"
  "hier_c;PASS;$NEED_HIER;--topology coh_hier --data-bytes 16 --n-cached 3 --n-uncached 0 --n-hubs 2 --n-lines 2 --n-ops 300;"
  "hier_cu;PASS;$NEED_UNC;--topology coh_hier --data-bytes 8 --n-cached 2 --n-uncached 2 --n-hubs 2 --n-lines 3 --fwd-pct 60 --n-ops 300;"
  "hier_cu_wide;PASS;$NEED_HIER;--topology coh_hier --data-bytes 32 --n-cached 3 --n-uncached 1 --n-hubs 3 --n-lines 2 --n-ops 300;"
  "coh_unc_probe;PASS;accesses=[1-9][0-9]* probed_for_access=[1-9][0-9]* forwards=0;--topology coh_model --n-cached 3 --n-uncached 2 --n-lines 4 --data-bytes 16 --n-ops 300;"
  "coh_unc_fwd;PASS;$NEED_FWD;--topology coh_model --n-cached 3 --n-uncached 2 --n-lines 3 --data-bytes 8 --fwd-pct 70 --n-ops 300;"
  "uh_memq64;PASS;max_inflight=([4-9]|[1-9][0-9]);--topology uh_mem --queue 8 --data-bytes 8 --wait-max 2 --set mst.N_OPS=400 --set mst.MAX_OUT=8;"
  "ul_memq32;PASS;max_inflight=([3-9]|[1-9][0-9]);--topology ul_mem --queue 6 --data-bytes 4 --wait-max 1 --set mst.N_OPS=300 --set mst.MAX_OUT=8 --set mst.SEED=7;"
  "bug_tlq_source;FAIL:TL-MON.*VIOLATION TL D-[34];;--topology uh_mem --queue 8 --bug 1 --data-bytes 8 --set mst.N_OPS=300 --set mst.MAX_OUT=8;"
  "bug_tlq_add;FAIL:TL-MST.*SCOREBOARD;;--topology uh_mem --queue 8 --bug 6 --data-bytes 8 --set mst.N_OPS=500 --set mst.MAX_OUT=8 --set mst.ADDR_HI=512;"
  "bug_tl_source;FAIL:TL-MON.*VIOLATION TL D-3;;--topology uh_mem --bug 1 --data-bytes 8 --set mst.N_OPS=300;"
  "bug_tl_size;FAIL:TL-MON.*VIOLATION TL D-4;;--topology uh_mem --bug 2 --data-bytes 8 --set mst.N_OPS=300;"
  "bug_tl_get_ack;FAIL:TL-MON.*VIOLATION TL D-4;;--topology uh_mem --bug 3 --data-bytes 8 --set mst.N_OPS=300;"
  "bug_tl_corrupt_ack;FAIL:TL-MON.*VIOLATION TL D-5;;--topology uh_mem --bug 4 --data-bytes 8 --set mst.N_OPS=300;"
  "bug_tl_partial;FAIL:TL-MST.*SCOREBOARD;;--topology uh_mem --bug 5 --data-bytes 8 --set mst.N_OPS=300;"
  "bug_tl_add;FAIL:TL-MST.*SCOREBOARD;;--topology uh_mem --bug 6 --data-bytes 8 --set mst.N_OPS=400;"
  "bug_tl_misaligned;FAIL:TL-MON.*VIOLATION TL A-3;;twin:uh_mem64;+TL_FAULT=1"
  "bug_tl_mask;FAIL:TL-MON.*VIOLATION TL A-5;;twin:uh_mem64;+TL_FAULT=2"
  "bug_tl_burst_ctl;FAIL:TL-MON.*VIOLATION TL H-3;;twin:uh_mem64;+TL_FAULT=3"
  "bug_tl_param;FAIL:TL-MON.*VIOLATION TL A-2;;twin:uh_mem64;+TL_FAULT=4"
  "bug_hub_stale;FAIL:SCOREBOARD.*(golden|stale);;twin:coh_model3;+TL_HFAULT=1"
  "bug_hub_missing_probe;FAIL:SCOREBOARD.*(single-writer|golden);;twin:coh_model3;+TL_HFAULT=2"
  "bug_hub_weak_grant;FAIL:TL-MON.*VIOLATION TL D-8;;twin:coh_model3;+TL_HFAULT=3"
  "bug_cache_probeack;FAIL:TL-MON.*VIOLATION TL C-5;;twin:coh_model3;+TL_CFAULT=1"
  "bug_cache_acksink;FAIL:TL-MON.*VIOLATION TL E-1;;twin:coh_model3;+TL_CFAULT=2"
  "bug_rtlc_probeack;FAIL:TL-MON.*VIOLATION TL C-5;;$COH_RTL --bug 1;"
  "bug_rtlc_acksink;FAIL:TL-MON.*VIOLATION TL E-1;;$COH_RTL --bug 2;"
  "bug_rtlc_lost_probe_data;FAIL:SCOREBOARD;;$COH_RTL --bug 3;"
  "bug_rtlc_lost_release_data;FAIL:SCOREBOARD;;$COH_RTL --bug 4;"
  "bug_rtlc_foreign_word;FAIL:TL-TAP.*SCOREBOARD client [0-9]+ wrote back line [0-9]+ with word 0;;$COH_RTL --bug 5;"
  "bug_hub_stale_rtlword;FAIL:TL-(CACHE|TAP|HUB).*SCOREBOARD.*word [4-7];;$COH_RTL --set hub.FAULT_AGENT=2;+TL_HFAULT=1"
  "bug_xbar_misroute;FAIL:TL-NET.*VIOLATION TL N-1;;twin:xbar_uh64;+TL_XFAULT=1"
  "bug_xbar_source;FAIL:TL-NET.*VIOLATION TL N-2;;twin:xbar_uh64;+TL_XFAULT=2"
  "bug_xbar_altered;FAIL:TL-NET.*VIOLATION TL N-3;;twin:xbar_uh64;+TL_XFAULT=3"
  "bug_xbar_resp;FAIL:TL-NET.*VIOLATION TL N-4;;twin:xbar_uh64;+TL_XFAULT=4"
  "bug_xbar_decode_routed;FAIL:TL-NET.*VIOLATION TL N-7;;twin:xbar_unmapped;+TL_XFAULT=7"
  "bug_xbar_decode_not_denied;FAIL:TL-NET.*VIOLATION TL N-7;;twin:xbar_unmapped;+TL_XFAULT=8"
  "bug_xbar_sink;FAIL:TL-NET.*VIOLATION TL N-5;;twin:hier_c;+TL_XFAULT=5"
  "bug_xbar_probe;FAIL:TL-NET.*VIOLATION TL N-6;;twin:hier_c;+TL_XFAULT=6"
  "bug_hub_uncached_write;FAIL:SCOREBOARD.*golden;;twin:coh_unc_probe;+TL_HFAULT=4"
  "bug_hub_uncached_get;FAIL:SCOREBOARD.*golden;;twin:coh_unc_probe;+TL_HFAULT=5"
  "bug_hier_uncached_write;FAIL:SCOREBOARD.*golden;;twin:hier_cu;+TL_HFAULT=4"
  "bug_cache_update_opcode;FAIL:TL-MON.*VIOLATION TL U-1;;twin:coh_unc_fwd;+TL_CFAULT=3"
  "bug_cache_update_size;FAIL:TL-MON.*VIOLATION TL U-2;;twin:coh_unc_fwd;+TL_CFAULT=4"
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
       if ! "$HERE/tools/tilelink/build.sh" "$name" "$out" $opts > "$out.build.log" 2>&1; then
         echo "BUILD FAILED  $name (see $out.build.log)" | tee -a "$SUMMARY"; rc=1; continue
       fi
       exe="$out/obj/Vtb" ;;
  esac
  # shellcheck disable=SC2086
  taskset -c "$CPUS" prlimit --as=8589934592 timeout "$RUN_TIMEOUT" "$exe" $plus > "$out.run.log" 2>&1
  if [ "$expect" = PASS ]; then
    if grep -q "^TL E2E PASS" "$out.run.log" && ! grep -q "VIOLATION\|SCOREBOARD\|TL E2E FAIL" "$out.run.log" && grep -qE "$need" "$out.run.log"; then
      echo "ok   $name: $(grep -m1 -E 'TL-(MON|MST|HUB).*(CLEAN|PASS)' "$out.run.log" | cut -c1-200)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: expected PASS with /$need/ (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  else
    pat=${expect#FAIL:}
    if grep -q "^TL E2E FAIL" "$out.run.log" && ! grep -q "^TL E2E PASS" "$out.run.log" && grep -qE "$pat" "$out.run.log" && ! grep -q "timeout, no completion" "$out.run.log"; then
      echo "ok   $name: fault caught ($pat): $(grep -m1 -E "$pat" "$out.run.log" | cut -c1-170)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: the injected fault was NOT caught by '$pat' (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  fi
done
exit $rc
