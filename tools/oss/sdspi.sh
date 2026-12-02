#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# ZipCPU/sdspi (rtl/spi/sdspi.v, the SPI-mode SD card controller with a WISHBONE slave, GPL-3.0) as the SPI-mode host of our SD card model
# (crates/periph-carc SdCard + SdMonitor): clone at the pinned commit, build under Carcilator with tools/oss/rtl/tb_sdspi.sv (the C driver
# sw/sdspidrv.c ported to WISHBONE tasks): 400 kHz init, CMD8, ACMD41, CMD58, then 25 MHz sector writes and read-backs.
# The design is unmodified; only rtl/spi/*.v are compiled (bench/, sw/, formal/ are not run). Results: docs/ref/oss-sdspi.md.
# Usage: tools/oss/sdspi.sh [out dir]      Prints `OSS sdspi: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 1500), SDSPI_DEFS (extra carcilator args, e.g. -GHC=0).
set -eu
. "$(dirname "$0")/common.sh"
PIN=a7403ac9d99251c560f997a34aea14d6fa719e03
OUT=${1:-$OSS/out/sdspi}
oss_clone sdspi https://github.com/ZipCPU/sdspi "$PIN"
RTL=$OSS/sdspi/rtl/spi
oss_shell_crates periph-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/periph/gen_shell.py" --proto sd --out "$OUT/shell.sv"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-sdspi}
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} ${SDSPI_DEFS:-} -Mdir obj --top-module tb -Wno-fatal -I"$RTL" \
  "$OUT/shell.sv" "$RTL"/*.v "$HERE/tools/oss/rtl/tb_sdspi.sv" --rust-dep periph-carc="$HERE/crates/periph-carc" > build.log 2>&1 \
  || { tail -40 build.log; echo "OSS sdspi: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb > run.log 2>&1
rc=$?
set -e
grep -E "^SDSPI" run.log | head -40
ids=$(grep -h "VIOLATION \[" run.log | sed -E 's/.*VIOLATION \[[^]]*\] (SD-[A-Za-z0-9]+) .*/\1/' | sort | uniq -c | tr '\n' ' ')
echo "checker rules: $ids"
# the documented finding: the controller stops SCK right after a data block / CRC status token (SD-T8, docs/ref/oss-sdspi.md); no other rule may appear
only=$(grep -h "VIOLATION \[" run.log | grep -vc " SD-T8 " || true)
if [ $rc -eq 0 ] && grep -q "^SDSPI: PASS" run.log && [ "$only" = 0 ]; then
  echo "OSS sdspi: PASS"
else
  echo "OSS sdspi: FAIL (rc=$rc)"; exit 1
fi
