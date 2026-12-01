#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# alexforencich/verilog-pcie, example/Alveo/fpga (AU280 / fpga_au280.v top, pcie4c_uscale_plus (PCIE4C), 512-bit, MSI-X): clone at the
# pinned commit, generate the pcie4 shell from tools/oss/cfg/vpcie_au280.json, build under Carcilator and run the host program
# `vpcie_alveo` (crates/pcie4-carc/src/oss_programs.rs). The design is unmodified: its `pcie4c_uscale_plus_0` instance is the shell
# and its IBUFDS_GTE4 is tools/oss/rtl/ibufds_gte4.v. Results: docs/ref/oss-verilog-pcie-au280.md.
# Usage: tools/oss/verilog_pcie_au280.sh [out dir]      Prints `OSS verilog-pcie-au280: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 900), LIMIT_NS (simulated time, default 400000), VPCIE_CFG (another shell configuration json: the negative
#      control of the ext_tag_enable gate is a configuration without PCIE_CAP_OFFSET, which must make the script FAIL).
set -eu
. "$(dirname "$0")/common.sh"
PIN=25156a9a162c41c60f11f41590c7d006d015ae5a
OUT=${1:-$OSS/out/verilog_pcie_au280}
oss_clone verilog-pcie https://github.com/alexforencich/verilog-pcie "$PIN"
EX=$OSS/verilog-pcie/example/Alveo/fpga
oss_shell_crates pcie4-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/pcie4/gen_shell.py" "${VPCIE_CFG:-$HERE/tools/oss/cfg/vpcie_au280.json}" "$OUT/shell.sv"
# the design's own source list (fpga_AU280/Makefile SYN_FILES), paths relative to example/Alveo/fpga
SRCS=$(sed -n 's/^SYN_FILES *+\?= *//p' "$EX/fpga_AU280/Makefile" | sed "s|^|$EX/|")
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-verilog-pcie-au280}
cd "$OUT"
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile --legacy-star-init --comb-nba-blocking ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb -DOSS_LIMIT_NS=${LIMIT_NS:-400000} \
  -Wno-fatal "$OUT/shell.sv" "$HERE/tools/oss/rtl/ibufds_gte4.v" $SRCS "$HERE/tools/oss/rtl/tb_vpcie_au280.sv" \
  --rust-dep pcie4-carc="$HERE/crates/pcie4-carc" > build.log 2>&1 || { tail -40 build.log; echo "OSS verilog-pcie-au280: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-900}" taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=vpcie_alveo +PCIE4_CHECK > run.log 2>&1
rc=$?
set -e
grep -E "PCIE4:|CHK-TL|Error|error" run.log | tail -40
if [ $rc -eq 0 ] && grep -q "^PCIE4: PASS" run.log && grep -q "^PCIE4: vpcie: ext_tag_enable read as 1" run.log && ! grep -q "PCIE4: FAIL\|CHK-TL: .*FAIL" run.log; then
  echo "OSS verilog-pcie-au280: PASS"
else
  echo "OSS verilog-pcie-au280: FAIL (rc=$rc)"; exit 1
fi
