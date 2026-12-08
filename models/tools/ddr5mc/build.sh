#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E testbench of the DDR5 controller core under Carcilator: the controller foreign module (rtl/ddr5_mc/ddr5_mc_core.sv, crates/ddr5-mc-carc) drives
# the DFI PHY foreign module (rtl/dfi_ref/dfi_phy.sv, crates/dfi-phy-carc: PHY + device model + DFI checker + device checker) under the SV bench
# rtl/ddr5_mc/tb_ddr5_mc.sv (generator and independent scoreboard).
# Usage: tools/ddr5mc/build.sh <width 4|8|16> <density Gb> <grade> <bin A|B|C> <refresh 0 = REFab | 1 = REFsb> <out dir>     e.g.  tools/ddr5mc/build.sh 8 16 4800 B 0 out
# Run:   <out dir>/obj/Vtb [+SEED=..] [+NOPS=..] [+MCFAULT=..] ...    (under `timeout` and `prlimit`)
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list), CARCILATOR_TARGET_DIR,
#      DDR5MC_CARGO_TARGET (cargo target dir of the params tool), TMPDIR, CARGO_JOBS.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
W=$1; D=$2; G=$3; B=$4; R=$5; OUT=$6
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ddr5mc2/tmp}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
for c in dfi-phy-carc ddr5-mc-carc; do
  sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"
done
export CARGO_TARGET_DIR=${DDR5MC_CARGO_TARGET:-/mnt/bulk/carc-target/ddr5mc2-cargo}
(cd "$HERE/crates/dfi-phy-carc" && taskset -c "$CPUS" cargo build -j"${CARGO_JOBS:-4}" --release --bin dfi_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/dfi_params" ddr5 "$W" "$D" "$G" "$B" > "$OUT/dfi_params.svh"
echo "localparam int P_REFSB = $R;" >> "$OUT/dfi_params.svh"
echo "localparam int P_DENSITY = $D;" >> "$OUT/dfi_params.svh"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/ddr5mc2-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/dfi_ref" \
  "$HERE/rtl/dfi_ref/dfi_phy.sv" "$HERE/rtl/ddr5_mc/ddr5_mc_core.sv" "$HERE/rtl/ddr5_mc/tb_ddr5_mc.sv" \
  --rust-dep dfi-phy-carc="$HERE/crates/dfi-phy-carc" --rust-dep ddr5-mc-carc="$HERE/crates/ddr5-mc-carc"
