#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Xilinx/open-nic-shell (AU250, one QDMA, one CMAC port, the p2p plugin) on our QDMA shell, the CMAC stubbed as a loopback: clone at the
# pinned commit, generate the QDMA shell from tools/oss/cfg/open_nic_qdma.json, the AXI crossbar and CMAC stand-ins from the design's own
# vivado_ip/*.tcl and cmac wrapper, build under Carcilator with the behavioural stand-ins of tools/oss/rtl/standins and run the host program
# `open_nic` (crates/qdma-carc/src/oss_open_nic.rs). The design is unmodified, built with `__au250__` and `__synthesis__` (its real QDMA /
# CMAC / system-configuration path, not its own simulation bypass). Nothing of the design's Vivado flow (script/build.tcl) is run: only its
# sources and the *.tcl property files are read. Results: docs/ref/oss-open-nic.md.
# Usage: tools/oss/open_nic.sh [out dir]      Prints `OSS open-nic: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 3000), LIMIT_NS (simulated time, default 3000000), OSS_CARC_ARGS (more Carcilator arguments).
set -eu
. "$(dirname "$0")/common.sh"
PIN=940907fc99fc8d73dbea0028b3a23095a660a42a
OUT=${1:-$OSS/out/open_nic}
oss_clone open-nic-shell https://github.com/Xilinx/open-nic-shell "$PIN"
OS=$OSS/open-nic-shell
oss_shell_crates pcie4-carc qdma-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/oss/tcl_cfg_check.py" --lenient "$OS/src/qdma_subsystem/vivado_ip/qdma_no_sriov_au250.tcl" "$HERE/tools/oss/cfg/open_nic_qdma.json"
python3 -I "$HERE/tools/oss/ip_ports_check.py" "$HERE/tools/qdma/gen_shell.py" "$OS/src/qdma_subsystem/qdma_subsystem_qdma_wrapper.v" qdma_no_sriov "$HERE/tools/oss/cfg/open_nic_qdma.json"
python3 -I "$HERE/tools/qdma/gen_shell.py" "$HERE/tools/oss/cfg/open_nic_qdma.json" "$OUT/shell.sv"
python3 -I "$HERE/tools/oss/gen_xbars.py" "$OUT/oss_xbars.sv" "$OS"
python3 -I "$HERE/tools/oss/gen_cmac.py" "$OS/src/cmac_subsystem/cmac_subsystem_cmac_wrapper.sv" "$OUT/cmac.sv"
# the design's sources as script/build.tcl reads them: every .v / .sv of src/<module>/ and src/, the plugin's p2p files; the SoC-only
# zynq_usplus_ps is not part of the AU250 build
SRCS=$(ls "$OS"/src/*/*.sv "$OS"/src/*/*.v "$OS"/src/open_nic_shell.sv "$OS"/plugin/p2p/*.sv "$OS"/plugin/p2p/box_*/*.v | grep -v zynq_usplus_ps)
ST="$HERE/tools/oss/rtl/standins"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-open-nic}
cd "$OUT"
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb -Wno-fatal \
  -D__au250__ -D__synthesis__ -DOSS_LIMIT_NS=${LIMIT_NS:-3000000} \
  -I"$OS/src" -I"$OS/plugin/p2p/box_250mhz" -I"$OS/plugin/p2p/box_322mhz" \
  $SRCS "$ST"/xpm_cdc.sv "$ST"/xpm_fifo.sv "$ST"/xpm_memory.sv "$ST"/oss_axil_xbar.sv "$OUT/oss_xbars.sv" "$ST"/oss_axil_cdc.sv \
  "$ST"/oss_clocks.sv "$ST"/oss_ecc_axis.sv "$ST"/oss_axil_regs.sv "$ST"/oss_cmac_core.sv "$OUT/cmac.sv" \
  "$HERE/tools/oss/rtl/ibufds_gte4.v" "$OUT/shell.sv" "$HERE/tools/oss/rtl/tb_open_nic.sv" \
  --rust-dep qdma-carc="$HERE/crates/qdma-carc" > build.log 2>&1 || { tail -40 build.log; echo "OSS open-nic: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-3000}" taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=open_nic +PCIE4_CHECK > run.log 2>&1
rc=$?
set -e
grep -E "PCIE4:|CHK-TL|Error|error" run.log | tail -40
if [ $rc -eq 0 ] && grep -q "^PCIE4: PASS" run.log && ! grep -q "PCIE4: FAIL\|CHK-TL: .*FAIL" run.log; then
  echo "OSS open-nic: PASS"
else
  echo "OSS open-nic: FAIL (rc=$rc)"; exit 1
fi
