#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# corundum/corundum, fpga/mqnic/Alveo/fpga_25g (AU250, run at 10 Gb/s: 64-bit XGMII at 156.25 MHz per channel): the PCIe / DMA / queue-manager / MAC part of the NIC on an UltraScale+
# target. Clone at the pinned commit, generate the pcie4 shell from tools/oss/cfg/corundum_au250.json and the testbench of `fpga_core` (tools/oss/gen_corundum_tb.py: our shell on its
# PCIe ports; every Ethernet channel's XGMII goes through corundum's own 10GBASE-R PCS (lib/eth eth_phy_10g) to the block interface, where our link partner takes over:
# crates/eth-carc EthNicPartner = the Rust PCS / XGMII / MAC checkers of crates/eth plus a PCS transmitter that echoes the frames back through a misaligned bit stream with bitslip),
# build under Carcilator and run the host program `corundum_mqnic` (crates/pcie4-carc/src/oss_corundum.rs). The packet the host sends leaves the NIC through its MAC (eth_mac_10g)
# and PCS, is checked by our models bit for bit (pattern, FCS, 66-bit blocks, scrambler, control codes, block sequence, deficit idle count), comes back through our PCS transmitter,
# the NIC's PCS finds block lock on it, and the host receives it with the RX checksum: both directions are judged. Results: docs/ref/oss-corundum.md.
# Usage: tools/oss/corundum.sh [out dir]      Prints `OSS corundum: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 1800), LIMIT_NS (simulated time, default 1500000).
set -eu
. "$(dirname "$0")/common.sh"
PIN=1ca0151b97af85aa5dd306d74b6bcec65904d2ce
OUT=${1:-$OSS/out/corundum${ETH_RATE:+_r$ETH_RATE}}
oss_clone corundum https://github.com/corundum/corundum "$PIN"
EX=$OSS/corundum/fpga/mqnic/Alveo/fpga_25g
oss_shell_crates pcie4-carc eth-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/pcie4/gen_shell.py" "$HERE/tools/oss/cfg/corundum_au250.json" "$OUT/shell.sv"
python3 -I "$HERE/tools/eth/gen_shell.py" --out "$OUT/eth_shell.sv"
# configuration of the design: fpga_AU250_10g/config.tcl's 10 Gb/s operation (the PTP clock is the XGMII clock, 6.4 ns), with the queue managers shrunk (8 TX / 8 RX queues, 4 event queues and
# interrupts) and one interface of two ports (PORTS_PER_IF=1 makes mqnic_rx_queue_map elaborate a zero-width part-select, docs/ref/oss-corundum.md)
# ETH_RATE=25 (tools/oss/corundum25.sh): the native 25 Gb/s clocks, fpga_core's own PTP clock parameters
PTPOVR="PTP_CLK_PERIOD_NS_NUM=32 PTP_CLK_PERIOD_NS_DENOM=5"
[ "${ETH_RATE:-10}" = 25 ] && PTPOVR=""
python3 -I "$HERE/tools/oss/gen_corundum_tb.py" "$EX/rtl/fpga_core.v" "$OUT/shell.sv" "$OUT/tb.sv" EQN_WIDTH=2 TX_QUEUE_INDEX_WIDTH=3 RX_QUEUE_INDEX_WIDTH=3 IF_COUNT=1 PORTS_PER_IF=2 $PTPOVR
# the design's own source list (fpga_AU250/Makefile SYN_FILES), minus the board top, the GTY transceiver wrappers (vendor primitives) and the board-only modules; lib/eth's eth_phy_10g is the PCS
SRCS=$(sed -n 's/^SYN_FILES *+\?= *//p' "$EX/fpga_AU250/Makefile" | grep -v -E "fpga_au200\.v|eth_xcvr_phy_10g_gty|debounce_switch|sync_signal" | sed "s|^|$EX/|")
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-corundum}
cd "$OUT"
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile --legacy-star-init --comb-nba-blocking ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb \
  -DOSS_LIMIT_NS=${LIMIT_NS:-1500000} -Wno-fatal "$OUT/shell.sv" "$OUT/eth_shell.sv" $SRCS "$OUT/tb.sv" \
  --rust-dep pcie4-carc="$HERE/crates/pcie4-carc" --rust-dep eth-carc="$HERE/crates/eth-carc" > build.log 2>&1 || { tail -40 build.log; echo "OSS corundum: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-1800}" taskset -c "$CPUS" prlimit --as=${RUN_AS:-17179869184} -- ./obj/Vtb +PCIE4_HOST=corundum_mqnic +PCIE4_CHECK > run.log 2>&1
rc=$?
set -e
grep -E "PCIE4:|CHK-TL|ETH NIC|ETH VIOLATION|Error|error" run.log | tail -40
# the host program and the PCIe checkers pass, and our Ethernet models saw the packet leave (1028 octets: the 1024 bytes and the FCS, pattern and FCS correct), echoed it back, and no
# ETH rule was violated by the NIC's MAC / PCS
if [ $rc -eq 0 ] && grep -q "^PCIE4: PASS" run.log && ! grep -q "PCIE4: FAIL\|CHK-TL: .*FAIL" run.log \
   && ! grep -q "ETH VIOLATION\|ETH NIC.*(FAIL)" run.log \
   && grep -q "ETH NIC .*: tx frame #1: 1028 octets, FCS ok, pattern ok" run.log && grep -q "ETH NIC .*: echoed #1: 1028 octets" run.log; then
  echo "OSS corundum: PASS"
else
  echo "OSS corundum: FAIL (rc=$rc)"; exit 1
fi
