#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# ZipCPU/qspiflash rtl/spixpress.v (the low-logic WISHBONE SPI flash controller, LGPL-3.0, unmodified) against the xSPI NOR flash model
# (crates/xspi-carc XspiDevice in its power-up 1S-1S-1S mode) and the xSPI checker (XspiMonitor): clone at the pinned commit, read the build
# files (Makefile, rtl/Makefile, bench/cpp/Makefile: Verilator + C++ benches, not used here), compile only rtl/spixpress.v under Carcilator with
# tools/oss/rtl/tb_spixpress.sv, run: JEDEC ID, 64 KB erase, page program, single and pipelined reads (the 03h Read Zero Latency command),
# NOR AND semantics, erase again. Results: docs/ref/oss-xspi-flash.md.
# Usage: tools/oss/xspi_flash.sh [out dir]      Prints `OSS xspi_flash: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 1500).
set -eu
. "$(dirname "$0")/common.sh"
PIN=f0a3d2ac4c0e2d4bd2a7847bc0df24bb3a7c11ad
OUT=${1:-$OSS/out/xspi_flash}
oss_clone qspiflash https://github.com/ZipCPU/qspiflash "$PIN"
RTL=$OSS/qspiflash/rtl
oss_shell_crates xspi-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/xspi/gen_shell.py" --out "$OUT/shell.sv"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-xspi-flash}
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb -Wno-fatal -I"$RTL" \
  "$OUT/shell.sv" "$RTL/spixpress.v" "$HERE/tools/oss/rtl/tb_spixpress.sv" --rust-dep xspi-carc="$HERE/crates/xspi-carc" > build.log 2>&1 \
  || { tail -40 build.log; echo "OSS xspi_flash: FAIL (build)"; exit 1; }
run() {  # run <tag> [plusargs]: sets rc, writes run.<tag>.log
  local tag=$1; shift
  set +e
  timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb "$@" > "run.$tag.log" 2>&1
  rc=$?
  set -e
}
# 1) edge-aligned CS# and SCK (the design's pins as documented): functional PASS; the checker reports tCSHCKH (XSPI-S4) once per memory read
run base
grep -E "^SPIXPRESS" run.base.log | head -40
ids=$(grep -h "VIOLATION \[" run.base.log | sed -E 's/.*VIOLATION \[[^]]*\] (XSPI-[A-Za-z0-9]+) .*/\1/' | sort | uniq -c | tr '\n' ' ')
echo "checker rules (edge-aligned CS#): $ids"
only=$(grep -h "VIOLATION \[" run.base.log | grep -vc " XSPI-S4 " || true)
ok1=0
if [ $rc -eq 0 ] && grep -q "^SPIXPRESS: PASS" run.base.log && [ "$only" = 0 ]; then ok1=1; fi
# 2) CS# delayed 14.5 ns after SCK (more than half a 50 MHz clock + tCKLCSH): no violation at all
run csdelay +CSDELAY=14500
grep -E "^SPIXPRESS" run.csdelay.log | head -5
nviol=$(grep -c "VIOLATION \[" run.csdelay.log || true)
echo "checker violations (CS# delayed 14.5 ns): $nviol"
ok2=0
if [ $rc -eq 0 ] && grep -q "^SPIXPRESS: PASS" run.csdelay.log && [ "$nviol" = 0 ]; then ok2=1; fi
if [ $ok1 = 1 ] && [ $ok2 = 1 ]; then
  echo "OSS xspi_flash: PASS"
else
  echo "OSS xspi_flash: FAIL (edge-aligned ok=$ok1, delayed ok=$ok2)"; exit 1
fi
