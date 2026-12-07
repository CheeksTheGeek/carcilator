#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the Versal Soft DDR4 shell testbench under Carcilator: the port-exact shell (tools/memshell/gen_shell.py versal_x72_axi), the DDR4 component shell
# (tools/ddr4/gen_shell.py), rtl/ddr4_mig (DFI PHY shell), rtl/versal_ddr4 (the foreign core, the testbench and its SV reference) and the foreign-module
# crates ddr4-carc (the DRAM device model) and ddr4-mig-carc (controller, DFI PHY, monitors, the Versal shell core).
# Usage: tools/memshell/build_versal.sh <out dir> [-- extra carcilator args]      Run: <out dir>/obj/Vtb [+DDR4_PATH=fast] +DDR4_UNINIT=zero [+NOPS=..] [+SEED=..] [+V4_FAULT=n]
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list, default 3), CARC_TAG (target dir prefix, default memshell),
#      TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT=$1; shift
[ "${1:-}" = "--" ] && shift
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/memshell/tmp}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr4-carc/Cargo.toml.in" > "$HERE/crates/ddr4-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr4-mig-carc/Cargo.toml.in" > "$HERE/crates/ddr4-mig-carc/Cargo.toml"
python3 -I "$HERE/tools/memshell/gen_shell.py" versal_x72_axi --name ddr4_0 -o "$OUT/ddr4_0.sv"
python3 -I "$HERE/tools/ddr4/gen_shell.py" 8 4 DDR4-2666U --tck 750 --name ddr4_comp -o "$OUT/comp.sv"
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-memshell}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -Wno-MULTIDRIVEN \
  -I"$HERE/rtl/ddr4_mig" "$@" \
  "$OUT/comp.sv" "$HERE/rtl/ddr4_mig/ddr4_mig_cores.sv" "$HERE/rtl/versal_ddr4/versal_cores.sv" "$OUT/ddr4_0.sv" "$HERE/rtl/versal_ddr4/tb_versal.sv" \
  --rust-dep ddr4-carc="$HERE/crates/ddr4-carc" --rust-dep ddr4-mig-carc="$HERE/crates/ddr4-mig-carc"
