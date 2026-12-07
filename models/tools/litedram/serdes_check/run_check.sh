#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Compare our SIP stand-ins (iverilog) with the vendor OSERDESE3/ISERDESE3 models (xsim from the Vivado 2025.2 mount,
# used strictly as a black-box simulator oracle). Prints SERDES-MATCH per DATA_WIDTH. Cores 1-2 only.
# usage: run_check.sh [workdir]   (default /mnt/bulk/carc-scratch-models/litedram/xs)
set -u
HERE=$(cd "$(dirname "$0")" && pwd); M=$HERE/../models
WD=${1:-/mnt/bulk/carc-scratch-models/litedram/xs}; U=/mnt/bulk/carc-scratch-models/litedram/unisims
V=/mnt/ct101/tools/Xilinx/2025.2/Vivado
mkdir -p "$WD"; cd "$WD" || exit 1
export LIBRARY_PATH=/usr/lib/x86_64-linux-gnu XILINX_VIVADO=$V PATH=$V/bin:$PATH
export LD_LIBRARY_PATH=$V/lib/lnx64.o/Ubuntu/24:$V/lib/lnx64.o/Ubuntu       # libncurses.so.5 for xsim
for DW in 8 4; do
  rm -rf xsim.dir
  taskset -c 1-2 xvlog "$V/data/verilog/src/glbl.v" > /dev/null
  taskset -c 1-2 xvlog -sv -d DW=$DW "$HERE/tb_serdes.sv" > /dev/null
  taskset -c 1-2 xelab -L unisims_ver -L secureip tb glbl -s tb_s > xelab$DW.log 2>&1
  taskset -c 1-2 xsim tb_s -runall > ref$DW.out 2>&1
  iverilog -g2012 -DDW=$DW -s tb -s glbl -o ours$DW.vvp "$HERE/tb_serdes.sv" "$M/sip_serdes.v" \
      $U/OSERDESE3.v $U/ISERDESE3.v $U/glbl.v 2>&1 | grep -i error
  taskset -c 1-2 vvp ours$DW.vvp > ours$DW.out 2>&1
  echo "== DATA_WIDTH $DW =="
  python3 -I "$HERE/serdes_cmp.py" $DW ours$DW.out --ref ref$DW.out
done
