#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# corundum fpga_25g at its native 25 Gb/s: tools/oss/corundum.sh with ETH_RATE=25 (the XGMII / MAC clock of the design, 390.625 MHz = 64 bits per transfer at 25 Gb/s, instead of the
# 156.25 MHz 10 Gb/s operation of fpga_AU250_10g; fpga_core's own PTP clock parameters). Per channel corundum's eth_phy_10g (the 64b/66b PCS at 25.78125 Gb/s: the 25GBASE-R PCS of
# Clause 107 up to the PMA bit rate; the design has no RS-FEC and the 25G Ethernet Consortium / Clause 108 FEC is not enabled in it) feeds our 25GBASE-R link partner (crates/eth-carc
# EthNicPartner: the Clause 49 / 107 block, XGMII and MAC checkers plus a PCS transmitter that echoes the frames back with a misaligned bit stream and bitslip). Packets are judged both ways.
# Usage: tools/oss/corundum25.sh [out dir]      Prints `OSS corundum25: PASS|FAIL`.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
out=$(ETH_RATE=25 "$HERE/tools/oss/corundum.sh" "$@" 2>&1)
rc=$?
echo "$out" | tail -40 | sed 's/^OSS corundum:/OSS corundum25:/'
exit $rc
