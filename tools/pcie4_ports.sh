#!/bin/bash
# Regenerate docs/ref/pcie4_uscale_plus_ports.md (KIND=pcie4, default) or docs/ref/pcie4c_uscale_plus_ports.md (KIND=pcie4c): Vivado (batch, any
# host that can run it) generates pcie4_uscale_plus (xcu250) / pcie4c_uscale_plus (xcu50, a part with the PCIE4C block) at the four AXI widths
# (tools/pcie4/widths.tcl / widths_c.tcl) and the instantiation templates' port lists become the table.
# Env: KIND, VIVADO (vivado binary), WORK (scratch dir), LD_LIBRARY_PATH (on hosts without libncurses5/libtinfo5: a dir holding them).
set -eu
HERE=$(cd "$(dirname "$0")/.." && pwd)
KIND=${KIND:-pcie4}
VIVADO=${VIVADO:-/mnt/ct101/tools/Xilinx/2025.2/Vivado/bin/vivado}
case $KIND in
  pcie4)  TCL=widths.tcl;   DOC=pcie4_uscale_plus_ports.md;  WORK=${WORK:-/mnt/bulk/carc-scratch-models/vivado-ip} ;;
  pcie4c) TCL=widths_c.tcl; DOC=pcie4c_uscale_plus_ports.md; WORK=${WORK:-/mnt/bulk/carc-scratch-models/vivado-ip-c} ;;
  *) echo "KIND=$KIND: pcie4 or pcie4c"; exit 2 ;;
esac
mkdir -p $WORK/ip && cd $WORK
HOME=${VHOME:-$WORK/home} "$VIVADO" -mode batch -nojournal -nolog -source "$HERE/tools/pcie4/$TCL" > widths.log 2>&1
grep "^DONE" widths.log
python3 -I "$HERE/tools/pcie4/ports_table.py" $WORK/ip "$HERE/docs/ref/$DOC" $KIND
