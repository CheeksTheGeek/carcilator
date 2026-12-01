#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# corundum/corundum, fpga/mqnic/Alveo/fpga_100g (AU250): the PCIe / DMA / queue-manager part of the NIC on an UltraScale+ target. Clone at the pinned
# commit, generate the pcie4 shell from tools/oss/cfg/corundum_au250.json and the testbench of `fpga_core` (tools/oss/gen_corundum_tb.py:
# our shell on its PCIe ports, the CMAC / Ethernet ports STUBBED as a TX-to-RX loopback), build under Carcilator and run the host program
# `corundum_mqnic` (crates/pcie4-carc/src/oss_corundum.rs). Results: docs/ref/oss-corundum.md.
# Usage: tools/oss/corundum.sh [out dir]      Prints `OSS corundum: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 1800), LIMIT_NS (simulated time, default 1500000).
set -eu
. "$(dirname "$0")/common.sh"
PIN=1ca0151b97af85aa5dd306d74b6bcec65904d2ce
OUT=${1:-$OSS/out/corundum}
oss_clone corundum https://github.com/corundum/corundum "$PIN"
EX=$OSS/corundum/fpga/mqnic/Alveo/fpga_100g
oss_shell_crates pcie4-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/pcie4/gen_shell.py" "$HERE/tools/oss/cfg/corundum_au250.json" "$OUT/shell.sv"
# configuration of the design: fpga_AU250/config.tcl's, with the queue managers shrunk (8 TX / 8 RX queues, 4 event queues and interrupts) and one interface of two ports (PORTS_PER_IF=1 makes mqnic_rx_queue_map elaborate a zero-width part-select, docs/ref/oss-corundum.md)
python3 -I "$HERE/tools/oss/gen_corundum_tb.py" "$EX/rtl/fpga_core.v" "$OUT/shell.sv" "$OUT/tb.sv" EQN_WIDTH=2 TX_QUEUE_INDEX_WIDTH=3 RX_QUEUE_INDEX_WIDTH=3 IF_COUNT=1 PORTS_PER_IF=2
# the design's own source list (fpga_AU250/Makefile SYN_FILES), minus the board top, the CMAC / GTY wrapper and the board-only modules
SRCS=$(sed -n 's/^SYN_FILES *+\?= *//p' "$EX/fpga_AU250/Makefile" | grep -v -E "fpga_au200\.v|cmac_gty|debounce_switch|sync_signal" | sed "s|^|$EX/|")
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-corundum}
cd "$OUT"
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile --legacy-star-init --comb-nba-blocking ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb \
  -DOSS_LIMIT_NS=${LIMIT_NS:-1500000} -Wno-fatal "$OUT/shell.sv" $SRCS "$OUT/tb.sv" \
  --rust-dep pcie4-carc="$HERE/crates/pcie4-carc" > build.log 2>&1 || { tail -40 build.log; echo "OSS corundum: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-1800}" taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=corundum_mqnic +PCIE4_CHECK > run.log 2>&1
rc=$?
set -e
grep -E "PCIE4:|CHK-TL|Error|error" run.log | tail -40
if [ $rc -eq 0 ] && grep -q "^PCIE4: PASS" run.log && ! grep -q "PCIE4: FAIL\|CHK-TL: .*FAIL" run.log; then
  echo "OSS corundum: PASS"
else
  echo "OSS corundum: FAIL (rc=$rc)"; exit 1
fi
