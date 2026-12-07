#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# mczerski/SD-card-controller (OpenCores WISHBONE SD Card Controller, sdc_controller, LGPL-2.1) as the SD host of our SD card model
# (crates/periph-carc SdCard + SdMonitor): clone at the pinned commit, build under Carcilator with tools/oss/rtl/tb_sdc.sv (the driver
# of the design's own example software, DMA memory, 8 ns host output delay), run: init, 1-bit and 4-bit blocks, CMD23 + CMD25 / CMD18.
# The design is unmodified; only rtl/verilog/*.v are compiled (bench/, sim/, sw/, syn/ are not run). Results: docs/ref/oss-sdc.md.
# Usage: tools/oss/sdc.sh [out dir]      Prints `OSS sdc: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 1500), SDC_DEFS (extra carcilator args, e.g. -GHC=0).
set -eu
. "$(dirname "$0")/common.sh"
PIN=7a5dfa89744e77840dada990ebf7397a1dbe261d
OUT=${1:-$OSS/out/sdc}
oss_clone sdc https://github.com/mczerski/SD-card-controller "$PIN"
RTL=$OSS/sdc/rtl/verilog
oss_shell_crates periph-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/periph/gen_shell.py" --proto sd --out "$OUT/shell.sv"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-sdc}
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} ${SDC_DEFS:-} -Mdir obj --top-module tb -Wno-fatal -I"$RTL" \
  "$OUT/shell.sv" "$RTL"/*.v "$HERE/tools/oss/rtl/tb_sdc.sv" --rust-dep periph-carc="$HERE/crates/periph-carc" > build.log 2>&1 \
  || { tail -40 build.log; echo "OSS sdc: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb +PERIPH_PER_RULE=2 > run.log 2>&1
rc=$?
# negative runs, each must fail: a command written within one SD clock of the previous completion (+STALE_CLKS=0) completes with the previous response, and a
# DMA slave that acknowledges at once (+MEM_WAIT=0) makes the controller lose the first word of a block it writes (docs/ref/oss-sdc.md)
timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb +STALE_CLKS=0 +PERIPH_PER_RULE=2 > run_stale.log 2>&1
rc2=$?
timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb +MEM_WAIT=0 +PERIPH_PER_RULE=2 > run_memwait0.log 2>&1
rc3=$?
set -e
grep -E "^SDC" run.log | head -40
ids=$(grep -h "VIOLATION \[" run.log | sed -E 's/.*VIOLATION \[[^]]*\] (SD-[A-Za-z0-9]+) .*/\1/' | sort -u | tr '\n' ' ' | sed 's/ $//')
echo "checker rules: [$ids]"
echo "stale run: $(grep -c '^SDC: FAIL' run_stale.log) FAIL lines, first: $(grep -m1 '^SDC: FAIL' run_stale.log)"
echo "memwait0 run: $(grep -c '^SDC: FAIL' run_memwait0.log) FAIL lines, first: $(grep -m1 '^SDC: FAIL' run_memwait0.log)"
# the documented findings: the SD clock runs at 50 MHz from reset until the driver writes the divider (SD-T6) and the controller drives DAT1..DAT3 in 1-bit mode (SD-X2)
if [ $rc -eq 0 ] && grep -q "^SDC: PASS" run.log && [ "$ids" = "SD-T6 SD-X2" ] && [ $rc2 -eq 0 ] && [ $rc3 -eq 0 ] \
   && ! grep -q "^SDC: PASS" run_stale.log && ! grep -q "^SDC: PASS" run_memwait0.log; then
  echo "OSS sdc: PASS"
else
  echo "OSS sdc: FAIL (rc=$rc)"; exit 1
fi
