#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run one repro of tools/oss/repro/ with iverilog, Verilator and Carcilator and print each result line.
# Usage: tools/oss/repro/run.sh <name without .sv> [carcilator args...]    (scratch: $OSS/repro/<name>)
set -u
HERE=$(cd "$(dirname "$0")/../../.." && pwd)
N=$1; shift
OSS=${OSS:-/mnt/bulk/carc-scratch-models/oss}
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
S=$OSS/repro/$N; mkdir -p "$S"; cd "$S"
export TMPDIR=$OSS PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/oss-repro-$N}
SRC=$HERE/tools/oss/repro/$N.sv
echo "iverilog:   $(iverilog -g2012 -o t.vvp "$SRC" 2>&1 | head -2; vvp t.vvp 2>&1 | head -1)"
echo "verilator:  $( (verilator --binary --timing -Wno-fatal -Mdir vobj --top-module t "$SRC" >vlog 2>&1 && ./vobj/Vt 2>&1 | head -1) || { grep -m1 '%Error' vlog; } )"
echo "carcilator: $( (taskset -c 1-15,17-31 "$CARC" --binary --build --no-self-profile -Wno-fatal "$@" -Mdir cobj --top-module t "$SRC" >clog 2>&1 && ./cobj/Vt 2>&1 | head -1) || { grep -m1 '%Error' clog; } )"
