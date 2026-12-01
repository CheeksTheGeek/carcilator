#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# alexforencich/verilog-pcie, example/DE10_Agilex/fpga (Intel Agilex P-tile Avalon-ST, Gen4 x16, 2 x 256-bit segments, MSI-X in the
# application): same pinned clone as verilog_pcie.sh; generate the P-tile shell from tools/oss/cfg/vpcie_de10.json, the `pcie` module
# the design instantiates (tools/oss/gen_ptile_adapter.py, the IP instantiation boundary), build under Carcilator and run the host
# program `vpcie_alveo` (the design shares its register map with the Alveo example). Results: docs/ref/oss-verilog-pcie-ptile.md.
# Usage: tools/oss/verilog_pcie_ptile.sh [out dir]      Prints `OSS verilog-pcie-ptile: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 1200), LIMIT_NS (simulated time, default 400000).
set -eu
. "$(dirname "$0")/common.sh"
PIN=25156a9a162c41c60f11f41590c7d006d015ae5a
OUT=${1:-$OSS/out/verilog_pcie_ptile}
oss_clone verilog-pcie https://github.com/alexforencich/verilog-pcie "$PIN"
EX=$OSS/verilog-pcie/example/DE10_Agilex/fpga
oss_shell_crates pcie4-carc ptile-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/ptile/gen_shell.py" "$HERE/tools/oss/cfg/vpcie_de10.json" "$OUT/shell.sv"
python3 -I "$HERE/tools/oss/gen_ptile_adapter.py" "$EX/rtl/fpga.v" "$OUT/shell.sv" "$OUT/pcie.sv" ptile_de10
# the design's own source list (fpga_24B/Makefile SYN_FILES), paths relative to example/DE10_Agilex/fpga
SRCS=$(sed -n 's/^SYN_FILES *+\?= *//p' "$EX/fpga_24B/Makefile" | sed "s|^|$EX/|")
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-verilog-pcie-ptile}
cd "$OUT"
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile --legacy-star-init --comb-nba-blocking ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb \
  -DOSS_LIMIT_NS=${LIMIT_NS:-400000} -Wno-fatal -Wno-MULTIDRIVEN "$OUT/shell.sv" "$OUT/pcie.sv" "$HERE/tools/oss/rtl/reset_release.v" $SRCS \
  "$HERE/tools/oss/rtl/tb_vpcie_de10.sv" --rust-dep ptile-carc="$HERE/crates/ptile-carc" > build.log 2>&1 || { tail -40 build.log; echo "OSS verilog-pcie-ptile: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-1200}" taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=vpcie_alveo +PTILE_CHECK > run.log 2>&1
rc=$?
set -e
grep -E "PCIE4:|PTILE|CHK|Error|error" run.log | tail -40
if [ $rc -eq 0 ] && grep -q "^PCIE4: PASS" run.log && grep -q "^PTILE-CHK: PASS" run.log && ! grep -q "PCIE4: FAIL\|PTILE-CHK PT-\|PTILE-CHK: FAIL" run.log; then
  echo "OSS verilog-pcie-ptile: PASS"
else
  echo "OSS verilog-pcie-ptile: FAIL (rc=$rc)"; exit 1
fi
