#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Run a Vivado batch tcl on core 3: run_vivado.sh <tcl> <workdir>
set -eu
export LD_LIBRARY_PATH=/mnt/bulk/carc-scratch-models/vivado-libs
export HOME=$2/home
mkdir -p "$2/ip" "$HOME"
cd "$2"
exec taskset -c 3 timeout 1500 /mnt/ct101/tools/Xilinx/2025.2/Vivado/bin/vivado -mode batch -nojournal -nolog -source "$1" > "$2/run.log" 2>&1
