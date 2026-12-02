#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every bus-bridge end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/bridges/run_all.sh [name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/obus/br-out), CPUS (default 3, also used for the run), RUN_TIMEOUT,
#      OBUS_TARGET_ROOT / OBUS_TARGET_PREFIX / TMPDIR / CARC / CARC_SRC (see build.sh).
# A clean run passes when "BRIDGE E2E PASS" is present, no VIOLATION / SCOREBOARD / "E2E FAIL" line is, and every NEED pattern ('@@'-separated;
# the master's PASS line and BOTH monitors' CLEAN lines show the traffic the configuration is meant to exercise) is. A fault run passes only
# when "BRIDGE E2E FAIL" is present, "BRIDGE E2E PASS" is absent AND the defect's own rule ID / scoreboard line is in the log; a timeout line is
# never a catch. A fault run is the clean twin's binary plus +BR_FAULT=n (a pin fault in the bridge) or the twin built again with --bug N (RTL defect).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/obus/br-out}
RUN_TIMEOUT=${RUN_TIMEOUT:-300}
CPUS=${CPUS:-3}
export OBUS_TARGET_PREFIX=${OBUS_TARGET_PREFIX:-obus-br}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/obus/tmp}
mkdir -p "$OUT_ROOT" "$TMPDIR"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# the AXI manager must have used every burst kind and narrow / unaligned transfers; both monitors must have seen the traffic
NEED_ALL='AMBA-MGR.*narrow=[1-9][0-9]* unaligned=[1-9][0-9]* bursts\[F/I/W\]=\[[1-9][0-9]*, [1-9][0-9]*, [1-9][0-9]*\]@@WB-MON.*CLEAN.*burst_beats=[1-9]@@AMBA-MON.*CLEAN'
NEED_WB='WB-MST.*PASS.*wrap=[1-9][0-9]* burst_beats=[1-9][0-9]*@@WB-MON.*CLEAN@@AMBA-MON.*CLEAN'
NEED_AV='AMBA-MGR.*PASS.*writes=[1-9][0-9]* reads=[1-9][0-9]*@@AV-MON.*CLEAN@@AMBA-MON.*CLEAN'
NEED_AVALL='AMBA-MGR.*narrow=[1-9][0-9]* unaligned=[1-9][0-9]* bursts\[F/I/W\]=\[[1-9][0-9]*, [1-9][0-9]*, [1-9][0-9]*\]@@AV-MON.*CLEAN@@AMBA-MON.*CLEAN'
NEED_AVH='AV-HOST.*PASS.*read_bursts=[1-9][0-9]*@@AV-MON.*CLEAN@@AMBA-MON.*CLEAN'
NEED_TLA='AMBA-MGR.*PASS.*writes=[1-9][0-9]* reads=[1-9][0-9]*@@TL-MON.*CLEAN@@AMBA-MON.*CLEAN'
NEED_TLALL='AMBA-MGR.*narrow=[1-9][0-9]* unaligned=[1-9][0-9]* bursts\[F/I/W\]=\[[1-9][0-9]*, [1-9][0-9]*, [1-9][0-9]*\]@@TL-MON.*CLEAN@@AMBA-MON.*CLEAN'
NEED_TL='TL-MST.*PASS@@TL-MON.*CLEAN@@AMBA-MON.*CLEAN'

# name ; PASS or FAIL:<extended regex of the defect's own signature> ; NEED patterns ; gen_shell.py options (or twin:<name>) ; plusargs
CONFIGS=(
  "axi2wb32;PASS;$NEED_ALL;--topology axi2wb --wait-max 3;"
  "axi2wb32_nocti;PASS;AMBA-MGR.*narrow=[1-9]@@AMBA-MON.*CLEAN;--topology axi2wb --no-cti --wait-max 2 --set mst.SEED=5;"
  "axi2wb32_comb;PASS;$NEED_ALL;--topology axi2wb --wait-max 0 --set mst.SEED=9;"
  "axi2wb64;PASS;$NEED_ALL;--topology axi2wb --data-bytes 8 --wait-max 2 --set mst.SEED=3;"
  "axi2wb16;PASS;$NEED_ALL;--topology axi2wb --data-bytes 2 --wait-max 2 --set mst.SEED=4;"
  "axi2wb8;PASS;AMBA-MGR.*PASS@@AMBA-MON.*CLEAN;--topology axi2wb --data-bytes 1 --mem-aw 13 --wait-max 2 --set mst.SEED=6;"
  "axi2wb_pipe;PASS;$NEED_ALL;--topology axi2wb --pipelined --wait-max 3 --set mst.SEED=7;"
  "wb2axi32;PASS;$NEED_WB;--topology wb2axi;"
  "wb2axi64;PASS;$NEED_WB;--topology wb2axi --data-bytes 8 --set mst.SEED=9;"
  "wb2axi_pipe;PASS;$NEED_WB;--topology wb2axi --pipelined --set mst.SEED=3;"
  "wb2axi_nocti;PASS;WB-MST.*PASS@@AMBA-MON.*CLEAN;--topology wb2axi --no-cti --set mst.SEED=5;"
  "axi2av32;PASS;$NEED_AVALL;--topology axi2av;"
  "axi2av64;PASS;$NEED_AVALL;--topology axi2av --data-bytes 8 --set mst.SEED=3;"
  "axi2av_lw32;PASS;$NEED_AVALL;--topology axi2av --linewrap --set mst.SEED=5;"
  "axi2av_lw64;PASS;$NEED_AVALL;--topology axi2av --linewrap --data-bytes 8 --set mst.SEED=6;"
  "av2axi32;PASS;$NEED_AVH;--topology av2axi;"
  "av2axi64;PASS;$NEED_AVH;--topology av2axi --data-bytes 8 --set mst.SEED=3;"
  "axil2tl32;PASS;$NEED_TLA;--topology axil2tl;"
  "axi2tl32;PASS;$NEED_TLALL;--topology axi2tl;"
  "axi2tl64;PASS;$NEED_TLALL;--topology axi2tl --data-bytes 8 --set mst.SEED=3;"
  "tl2axil32;PASS;$NEED_TL;--topology tl2axil;"
  "tl2axi32;PASS;$NEED_TL;--topology tl2axi;"
  "tl2axi64;PASS;$NEED_TL;--topology tl2axi --data-bytes 8 --set mst.SEED=3;"
  "tl2axi5_32;PASS;$NEED_TL;--topology tl2axi5;"
  "bug_axi2wb_sel;FAIL:AMBA-MGR.*SCOREBOARD read id;;twin:axi2wb32;+BR_FAULT=1"
  "bug_axi2wb_eob;FAIL:WB-MON.*VIOLATION WB CTI-[34];;twin:axi2wb32;+BR_FAULT=2"
  "bug_axi2wb_rlast;FAIL:AMBA-MON.*VIOLATION AXI R-2;;twin:axi2wb32;+BR_FAULT=3"
  "bug_wb2axi_strobe;FAIL:WB-MST.*SCOREBOARD.*read adr;;twin:wb2axi32;+BR_FAULT=1"
  "bug_wb2axi_awlen;FAIL:AMBA-MON.*VIOLATION AXI W-1;;twin:wb2axi32;+BR_FAULT=2"
  "bug_wb2axi_wrap;FAIL:WB-MST.*SCOREBOARD.*read adr;;twin:wb2axi32;+BR_FAULT=3"
  "bug_axi2av_be;FAIL:AMBA-MGR.*SCOREBOARD read id;;twin:axi2av32;+BR_FAULT=1"
  "bug_axi2av_rlast;FAIL:AMBA-MON.*VIOLATION AXI R-2;;twin:axi2av32;+BR_FAULT=2"
  "bug_axi2av_rtl_nowrap;FAIL:AMBA-MGR.*SCOREBOARD read id;;--topology axi2av --linewrap --bug 6 --set mst.SEED=5;"
  "bug_av2axi_strobe;FAIL:AV-HOST.*SCOREBOARD;;twin:av2axi32;+BR_FAULT=1"
  "bug_av2axi_awlen;FAIL:AMBA-MON.*VIOLATION AXI W-1;;twin:av2axi32;+BR_FAULT=2"
  "bug_axi2tl_rlast;FAIL:AMBA-MON.*VIOLATION AXI R-2;;twin:axi2tl32;+BR_FAULT=1"
  "bug_axi2tl_mask;FAIL:TL-MON.*VIOLATION TL A-6|AMBA-MGR.*SCOREBOARD read id;;twin:axi2tl32;+BR_FAULT=2"
  "bug_tl2axi_strobe;FAIL:TL-MST.*SCOREBOARD;;twin:tl2axi32;+BR_FAULT=1"
  "bug_tl2axi_awlen;FAIL:AMBA-MON.*VIOLATION AXI W-1;;twin:tl2axi32;+BR_FAULT=2"
  "bug_wb_rtl_sel;FAIL:AMBA-MGR.*SCOREBOARD read id;;--topology axi2wb --bug 3 --wait-max 3;"
  "bug_axi_rtl_strobe;FAIL:WB-MST.*SCOREBOARD.*read adr;;--topology wb2axi --bug 1;"
  "bug_axi_rtl_rlast;FAIL:AMBA-MON.*VIOLATION AXI R-2;;--topology av2axi --bug 2;"
  "bug_avm_rtl_rd;FAIL:AV-MON.*VIOLATION AVM RD-1;;--topology axi2av --bug 1;"
  "bug_tl_rtl_source;FAIL:TL-MON.*VIOLATION TL D-3;;--topology axi2tl --bug 1;"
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
       if ! "$HERE/tools/bridges/build.sh" "$name" "$out" $opts > "$out.build.log" 2>&1; then
         echo "BUILD FAILED  $name (see $out.build.log)" | tee -a "$SUMMARY"; rc=1; continue
       fi
       exe="$out/obj/Vtb" ;;
  esac
  # shellcheck disable=SC2086
  taskset -c "$CPUS" prlimit --as=8589934592 timeout "$RUN_TIMEOUT" "$exe" $plus > "$out.run.log" 2>&1
  if [ "$expect" = PASS ]; then
    miss=""
    IFS=$'\n' read -r -d '' -a needs <<< "${need//@@/$'\n'}"
    for n in "${needs[@]}"; do grep -qE "$n" "$out.run.log" || miss="$miss /$n/"; done
    if grep -q "^BRIDGE E2E PASS" "$out.run.log" && ! grep -q "VIOLATION\|SCOREBOARD\|E2E FAIL" "$out.run.log" && [ -z "$miss" ]; then
      echo "ok   $name: $(grep -m1 'BRIDGE E2E PASS' "$out.run.log" | cut -c1-120) | $(grep -m1 'AMBA-MGR.*PASS\|WB-MST.*PASS' "$out.run.log" | cut -c1-230)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: expected PASS; missing:$miss (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  else
    pat=${expect#FAIL:}
    if grep -q "^BRIDGE E2E FAIL" "$out.run.log" && ! grep -q "^BRIDGE E2E PASS" "$out.run.log" && grep -qE "$pat" "$out.run.log" && ! grep -q "timeout, no completion" "$out.run.log"; then
      echo "ok   $name: fault caught ($pat): $(grep -m1 -E "$pat" "$out.run.log" | cut -c1-170)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: the injected fault was NOT caught by '$pat' (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  fi
done
exit $rc
