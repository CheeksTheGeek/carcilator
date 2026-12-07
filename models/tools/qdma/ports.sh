#!/bin/bash
# Regenerate docs/ref/qdma_ports.md: Vivado (batch) generates the qdma IP in the variants of tools/qdma/ports.tcl and the
# instantiation templates' port lists become the table (tools/qdma/ports_table.py). Nothing Vivado generates is committed.
# Env: VIVADO, WORK (scratch dir), VHOME (HOME for Vivado), LD_LIBRARY_PATH (a dir holding libtinfo5/libncurses5 if the host lacks them).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
VIVADO=${VIVADO:-/mnt/ct101/tools/Xilinx/2025.2/Vivado/bin/vivado}
WORK=${WORK:-/mnt/bulk/carc-scratch-models/qdma/vivado/ports}
export LD_LIBRARY_PATH=${LD_LIBRARY_PATH:-/mnt/bulk/carc-scratch-models/vivado-libs}
mkdir -p $WORK/ip && cd $WORK
HOME=${VHOME:-/mnt/bulk/carc-scratch-models/qdma/vivado/home} taskset -c "${CPUS:-1}" "$VIVADO" -mode batch -nojournal -nolog -source "$HERE/tools/qdma/ports.tcl" > ports.log 2>&1 || true
grep -E "^(DONE|PROPERR|ERROR)" ports.log
python3 -I "$HERE/tools/qdma/ports_table.py" $WORK/ip "$HERE/docs/ref/qdma_ports.md"
