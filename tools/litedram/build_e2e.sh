#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Carcilator native build of the LiteDRAM E2E bench: generated core + patched unisims + stand-ins + OUR DDR4 device model
# (crates/ddr4-carc as the foreign module behind the ddr4_comp shell). Heavy (30+ min on 2 cores): run it in the background.
# usage: build_e2e.sh <rundir> [core.v] [patched-unisim-dir]      Writes <rundir>/c.log ending with "rc=<exit>"; model: <rundir>/obj/Vtb
# env:   CPUS (taskset list, default 1-2)  CARCILATOR_TARGET_DIR (default /mnt/bulk/carc-target/litedram2-e2e)
#        CARC / CARC_SRC (as tools/ddr4/build.sh)   TB_DEFS (extra carcilator args, e.g. "-GNWORDS=64")
set -u
S=/mnt/bulk/carc-scratch-models/litedram
HERE=$(cd "$(dirname "$0")/../.." && pwd)
R=$1; CORE=${2:-$S/gen_f7/build/gateware/litedram_core.v}; U=${3:-$S/unisims_v}
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native TMPDIR=${TMPDIR:-/mnt/ssd/carc-ia/x1/tmp}
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/litedram2-e2e}
mkdir -p "$R" "$TMPDIR"; cd "$R" || exit 1
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr4-carc/Cargo.toml.in" > "$HERE/crates/ddr4-carc/Cargo.toml"
python3 -I "$HERE/tools/ddr4/gen_shell.py" 16 8 DDR4-1600K --tck 1250 --name ddr4_comp -o "$R/shell.sv" || exit 1
rm -rf obj
taskset -c "${CPUS:-1-2}" timeout "${BUILD_TIMEOUT:-14400}" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal \
  -DJEDEC -I"$HERE/tools/litedram" ${TB_DEFS:-} \
  "$HERE/tools/litedram/tb_litedram_ddr4.sv" "$R/shell.sv" "$HERE/tools/litedram/models/sip_serdes.v" \
  "$HERE/tools/litedram/models/mmcm_sim.v" "$CORE" "$U"/*.v \
  --rust-dep ddr4-carc="$HERE/crates/ddr4-carc" > c.log 2>&1
echo "rc=$?" >> c.log
