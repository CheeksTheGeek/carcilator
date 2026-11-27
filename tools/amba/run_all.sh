#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every AMBA end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/amba/run_all.sh [name ...]      (default: all)   Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/amba/out), CPUS, RUN_TIMEOUT
# A run "passes" when its expected line is present: "AMBA E2E PASS" for the clean topologies, "AMBA E2E FAIL" (and no PASS) for the
# fault-injected ones, where the checker or scoreboard must catch the defect.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/amba/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-300}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | expect (PASS|FAIL) | gen_shell.py options
CONFIGS=(
  "bram64|PASS|--topology bram --data-bytes 8 --set mgr.STRESS=1 --set mgr.EXPECT_EXCL=0 --set mgr.N_TXNS=400"
  "bram32|PASS|--topology bram --data-bytes 4 --id-bits 2 --set mgr.SEED=7 --set mgr.EXPECT_EXCL=0 --set mgr.N_TXNS=300"
  "bram128|PASS|--topology bram --data-bytes 16 --id-bits 8 --set mgr.STRESS=1 --set mgr.SEED=11 --set mgr.EXPECT_EXCL=0 --set mgr.N_TXNS=300 --set mgr.MAX_LEN=32"
  "pt_axi4|PASS|--topology passthru --data-bytes 8 --set mgr.STRESS=1 --set mgr.AW_LAG=10 --set mgr.N_TXNS=500 --set sub.STRESS=1 --set sub.SEED=5"
  "pt_axi5|PASS|--topology passthru --proto axi5 --data-bytes 4 --atomics --unique-id --set mgr.STRESS=1 --set mgr.N_TXNS=500 --set sub.STRESS=1 --set sub.SEED=9"
  "pt_axi3|PASS|--topology passthru --proto axi3 --data-bytes 8 --wid-depth 3 --set mgr.STRESS=1 --set mgr.W_INTERLEAVE=1 --set mgr.N_TXNS=400 --set sub.STRESS=1"
  "lite_rtl|PASS|--topology lite --data-bytes 4 --n-regs 16 --ro-regs 3 --set drv.N_REGS=16 --set drv.RO_REGS=3 --set drv.VALID_PCT=60 --set drv.READY_PCT=50"
  "lite_model|PASS|--topology litemodel --proto axil5 --data-bytes 8 --id-bits 3 --n-regs 16 --ro-regs 3 --set drv.N_REGS=16 --set drv.RO_REGS=3 --set regs.N_REGS=16 --set regs.RO_REGS=3"
  "stream_sparse|PASS|--topology stream --data-bytes 8 --user-per-byte 2 --set src.SPARSE=1 --set sink.SPARSE=1 --set src.VALID_PCT=60 --set sink.READY_PCT=55 --set src.N_PKTS=200 --set sink.N_PKTS=200"
  "stream_cont|PASS|--topology stream --data-bytes 4 --no-strb --continuous --set src.N_PKTS=150 --set sink.N_PKTS=150 --set src.VALID_PCT=70 --set sink.READY_PCT=60"
  "bug_strobe|FAIL|--topology bram --data-bytes 8 --bug 1 --set mgr.STRESS=1 --set mgr.EXPECT_EXCL=0 --set mgr.N_TXNS=200 --set mgr.MAX_CYCLES=40000"
  "bug_rlast|FAIL|--topology passthru --data-bytes 8 --bug 2 --set mgr.STRESS=1 --set mgr.N_TXNS=200 --set mgr.MAX_CYCLES=40000"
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
  timeout "$RUN_TIMEOUT" "$out/obj/Vtb" > "$out.run.log" 2>&1
  if [ "$expect" = PASS ]; then
    if grep -q "^AMBA E2E PASS" "$out.run.log" && ! grep -q "VIOLATION\|SCOREBOARD\|AMBA E2E FAIL" "$out.run.log"; then
      echo "ok   $name: $(grep '^AMBA E2E PASS' "$out.run.log")" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: expected PASS (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  else
    if grep -q "^AMBA E2E FAIL" "$out.run.log" && ! grep -q "^AMBA E2E PASS" "$out.run.log"; then
      echo "ok   $name: fault caught: $(grep -m1 'VIOLATION\|SCOREBOARD' "$out.run.log" | cut -c1-160)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: the injected fault was NOT caught (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  fi
done
exit $rc
