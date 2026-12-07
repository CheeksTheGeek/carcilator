#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# maswx/xdma_uart (fpga/rtl/xdma_uart.v: an XDMA IP, UltraScale+ Gen3 x16, AXI4-Lite master into an AXI UART Lite whose TX is wired to its
# RX) on our XDMA shell: clone at the pinned commit, generate the xdma shell from tools/oss/cfg/xdma_uart.json (read from the design's
# fpga/ip/ip_xdma.tcl), build under Carcilator with the AXI UART Lite stand-in and run the host program `xdma_uart`
# (crates/xdma-carc/src/oss_xdma_uart.rs). The design is unmodified. The design's Makefile (a Vivado flow) is not run: only fpga/rtl and the
# two fpga/ip/*.tcl files are read. Results: docs/ref/oss-xdma-uart.md.
# Usage: tools/oss/xdma_uart.sh [out dir]      Prints `OSS xdma-uart: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 1500), LIMIT_NS (simulated time, default 3000000), OSS_CARC_ARGS.
set -eu
. "$(dirname "$0")/common.sh"
PIN=957edcab5d48fdf972bf3c53af7733d9052ff920
OUT=${1:-$OSS/out/xdma_uart}
oss_clone xdma_uart https://github.com/maswx/xdma_uart "$PIN"
EX=$OSS/xdma_uart/fpga
oss_shell_crates pcie4-carc xdma-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
# the configuration must be the design's own: every property of its ip_xdma.tcl the shell generator reads is checked against the json
python3 -I "$HERE/tools/oss/tcl_cfg_check.py" "$EX/ip/ip_xdma.tcl" "$HERE/tools/oss/cfg/xdma_uart.json"
python3 -I "$HERE/tools/oss/ip_ports_check.py" "$HERE/tools/xdma/gen_shell.py" "$EX/rtl/xdma_uart.v" xdma_0 "$HERE/tools/oss/cfg/xdma_uart.json"
python3 -I "$HERE/tools/xdma/gen_shell.py" "$HERE/tools/oss/cfg/xdma_uart.json" "$OUT/shell.sv"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-xdma-uart}
cd "$OUT"
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb -Wno-fatal -DOSS_LIMIT_NS=${LIMIT_NS:-3000000} \
  "$EX/rtl/xdma_uart.v" "$HERE/tools/oss/rtl/standins/oss_uartlite.sv" "$HERE/tools/oss/rtl/ibufds_gte4.v" "$OUT/shell.sv" \
  "$HERE/tools/oss/rtl/tb_xdma_uart.sv" --rust-dep xdma-carc="$HERE/crates/xdma-carc" > build.log 2>&1 || { tail -40 build.log; echo "OSS xdma-uart: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=xdma_uart +PCIE4_CHECK > run.log 2>&1
rc=$?
set -e
grep -E "PCIE4:|CHK-TL|Error|error" run.log | tail -40
if [ $rc -eq 0 ] && grep -q "^PCIE4: PASS" run.log && ! grep -q "PCIE4: FAIL\|CHK-TL: .*FAIL" run.log; then
  echo "OSS xdma-uart: PASS"
else
  echo "OSS xdma-uart: FAIL (rc=$rc)"; exit 1
fi
