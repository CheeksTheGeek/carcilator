#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every APB / AHB end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/amba/run_apb_ahb.sh [name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/amba/out-apb-ahb), CPUS (default 1-2, also used for the run), RUN_TIMEOUT,
#      AMBA_TARGET_ROOT / AMBA_TARGET_PREFIX / TMPDIR / CARC / CARC_SRC (see build.sh).
# A clean run passes when "AMBA E2E PASS" is present and no VIOLATION / SCOREBOARD / "AMBA E2E FAIL" line is. A fault-injected run passes
# only when "AMBA E2E FAIL" is present, "AMBA E2E PASS" is absent AND the expected rule ID / scoreboard line of that defect is in the log:
# a timeout or an unrelated failure does not count as "caught".
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/amba/out-apb-ahb}
RUN_TIMEOUT=${RUN_TIMEOUT:-300}
CPUS=${CPUS:-1-2}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

AHB_SRAM_COMMON="--topology ahbsram --wait-max 3 --sram-aw 16 --err-lo 4096 --err-hi 4352 --set mgr.STRESS=1 --set mgr.ADDR_HI=65536 --set mgr.MEM_SIZE=65536 --set mgr.UNMAPPED_PCT=5 --set mgr.ERR_LO=4096 --set mgr.ERR_HI=4352 --set mgr.N_TXNS=700"
AHB_APB_COMMON="--data-bytes 4 --wait-max 3 --rsv-lo 64 --rsv-hi 128 --set mgr.STRESS=1 --set mgr.ADDR_HI=2048 --set mgr.MEM_SIZE=2048 --set mgr.UNMAPPED_PCT=5 --set mgr.ERR_LO=64 --set mgr.ERR_HI=128 --set mgr.MAX_SIZE=2 --set mgr.N_TXNS=600"
AHB_APB_MODEL="$AHB_APB_COMMON --set cmp.WAITS_HI=3 --set cmp.NOISE=1 --set cmp.ERR_LO=64 --set cmp.ERR_HI=128 --set cmp1.MEM_BASE=1024 --set cmp1.WAITS_HI=2 --set cmp1.SEED=9"
APB_REGS_COMMON="--topology apbreg --ro-regs 0 --n-regs 64 --rsv-lo 128 --rsv-hi 192 --set mgr.ADDR_HI=256 --set mgr.ERR_LO=128 --set mgr.ERR_HI=192 --set mgr.N_OPS=600"
APB4="--apb-version 4 --wait-max 3 --set mgr.VERSION=4 --set mon.VERSION=4"
# a 1KB SRAM window: back-to-back write then read of the same address (the read's address phase overlaps the write's data phase) is frequent
AHB_SRAM_TIGHT="--topology ahbsram --data-bytes 4 --wait-max 2 --sram-aw 16 --set mgr.STRESS=1 --set mgr.ADDR_HI=1024 --set mgr.B2B_PCT=90 --set mgr.EARLY_PCT=30 --set mgr.N_TXNS=900"
AHB_MODEL_COMMON="--topology ahbmodel --set mgr.STRESS=1 --set mgr.ADDR_HI=8192 --set mgr.N_TXNS=700 --set sub.STRESS=1"

# name | PASS or FAIL:<extended regex of the defect's own signature that must be in the log> | gen_shell.py options.
# Every fault run is its clean twin plus --bug N (and nothing else), so the only difference is the defect.
CONFIGS=(
  "apb4_regs|PASS|$APB_REGS_COMMON $APB4"
  "apb3_regs|PASS|$APB_REGS_COMMON --apb-version 3 --wait-max 2 --set mgr.VERSION=3 --set mon.VERSION=3"
  "apb4_regs_nowait|PASS|$APB_REGS_COMMON --apb-version 4 --wait-max 0 --set mgr.VERSION=4 --set mon.VERSION=4 --set mgr.B2B_PCT=60"
  "ahb_sram32|PASS|$AHB_SRAM_COMMON --data-bytes 4"
  "ahb_sram64|PASS|$AHB_SRAM_COMMON --data-bytes 8 --set mgr.SEED=5"
  "ahb_sram_nowait|PASS|--topology ahbsram --data-bytes 4 --wait-max 0 --sram-aw 16 --set mgr.STRESS=1 --set mgr.ADDR_HI=65536 --set mgr.N_TXNS=700 --set mgr.EARLY_PCT=0 --set mgr.BUSY_PCT=40"
  "ahb_sram_wr_rd|PASS|$AHB_SRAM_TIGHT"
  "ahb_model_lite|PASS|$AHB_MODEL_COMMON --data-bytes 4"
  "ahb_model_ahb5|PASS|$AHB_MODEL_COMMON --data-bytes 8 --ahb-excl --ahb-secure --ahb-ext-mem --set mgr.EXCL_PCT=20 --set sub.WAITS_HI=3"
  "ahb_model_be32|PASS|$AHB_MODEL_COMMON --data-bytes 8 --ahb-endian 2 --set mgr.LOCK_PCT=20"
  "ahb_apb_rtl|PASS|--topology ahbapb $AHB_APB_COMMON"
  "ahb_apb_model|PASS|--topology ahbapbmodel $AHB_APB_MODEL"
  "bug_sram_err1cycle|FAIL:AHB-MON.*VIOLATION AHB RS-1|$AHB_SRAM_COMMON --data-bytes 4 --bug 1"
  "bug_sram_subword|FAIL:SCOREBOARD.*read .*byte .* expected|$AHB_SRAM_TIGHT --bug 2"
  "bug_bridge_nosetup|FAIL:APB-MON.*VIOLATION APB SM-3|--topology ahbapb $AHB_APB_COMMON --bug 1"
  "bug_bridge_paddr|FAIL:APB-MON.*VIOLATION APB ST-1|--topology ahbapb $AHB_APB_COMMON --bug 2"
  "bug_bridge_nosetup_model|FAIL:APB-MON.*VIOLATION APB SM-3|--topology ahbapbmodel $AHB_APB_MODEL --bug 1"
  "bug_apbregs_strobe|FAIL:SCOREBOARD.*read .*got .* expected|$APB_REGS_COMMON $APB4 --bug 1"
)

rc=0
for c in "${CONFIGS[@]}"; do
  IFS='|' read -r name expect opts <<< "$c"
  if [ $# -gt 0 ]; then case " $* " in *" $name "*) ;; *) continue ;; esac; fi
  out="$OUT_ROOT/$name"
  # shellcheck disable=SC2086
  if ! "$HERE/tools/amba/build.sh" "$name" "$out" $opts > "$out.build.log" 2>&1; then
    echo "BUILD FAILED  $name (see $out.build.log)" | tee -a "$SUMMARY"; rc=1; continue
  fi
  taskset -c "$CPUS" prlimit --as=8589934592 timeout "$RUN_TIMEOUT" "$out/obj/Vtb" > "$out.run.log" 2>&1
  if [ "$expect" = PASS ]; then
    if grep -q "^AMBA E2E PASS" "$out.run.log" && ! grep -q "VIOLATION\|SCOREBOARD\|AMBA E2E FAIL" "$out.run.log"; then
      echo "ok   $name: $(grep '^AMBA E2E PASS' "$out.run.log")" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: expected PASS (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  else
    pat=${expect#FAIL:}
    if grep -q "^AMBA E2E FAIL" "$out.run.log" && ! grep -q "^AMBA E2E PASS" "$out.run.log" && grep -qE "$pat" "$out.run.log" && ! grep -q "timeout, no completion" "$out.run.log"; then
      echo "ok   $name: fault caught ($pat): $(grep -m1 -E "$pat" "$out.run.log" | cut -c1-170)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: the injected fault was NOT caught by '$pat' (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  fi
done
exit $rc
