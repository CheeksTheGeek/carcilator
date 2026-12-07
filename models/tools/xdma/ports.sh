#!/bin/bash
# Regenerate docs/ref/xdma_ports.md: Vivado (batch) generates the xdma IP in the variants of tools/xdma/ports.tcl and the
# instantiation templates' port lists become the table (tools/xdma/ports_table.py). Nothing Vivado generates is committed.
# Env: VIVADO, WORK (scratch dir), VHOME (HOME for Vivado), LD_LIBRARY_PATH (a dir holding libtinfo5/libncurses5 if the host lacks them).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
VIVADO=${VIVADO:-/mnt/ct101/tools/Xilinx/2025.2/Vivado/bin/vivado}
WORK=${WORK:-/mnt/bulk/carc-scratch-models/xdma/vivado/ports}
export LD_LIBRARY_PATH=${LD_LIBRARY_PATH:-/mnt/bulk/carc-scratch-models/vivado-libs}
mkdir -p $WORK/ip && cd $WORK
HOME=${VHOME:-/mnt/bulk/carc-scratch-models/xdma/vivado/home} taskset -c "${CPUS:-1-2}" "$VIVADO" -mode batch -nojournal -nolog -source "$HERE/tools/xdma/ports.tcl" > ports.log 2>&1 || true
grep -E "^(DONE|PROPERR)" ports.log
python3 -I "$HERE/tools/xdma/ports_table.py" $WORK/ip "$HERE/docs/ref/xdma_ports.md"
