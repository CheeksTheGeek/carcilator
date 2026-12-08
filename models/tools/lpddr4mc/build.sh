#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E testbench of the LPDDR4 controller core under Carcilator: the controller foreign module (rtl/lpddr4_mc/lpddr4_mc_core.sv, crates/lpddr4-mc-carc) drives
# the DFI PHY foreign module (rtl/dfi_ref/dfi_phy.sv MEM 3, crates/dfi-phy-carc: PHY + LPDDR4 device model + DFI checker + device checker) under the SV bench
# rtl/lpddr4_mc/tb_lpddr4_mc.sv (generator and independent scoreboard).
# Usage: tools/lpddr4mc/build.sh <DFI ratio 1|2> <tCK ps> <rate Mbps> <density Gb> <out dir>     e.g.  tools/lpddr4mc/build.sh 2 625 3200 8 out
# Run:   <out dir>/obj/Vtb [+SEED=..] [+NOPS=..] [+MCFAULT=..] [+REFPB=1 +PBBATCH=4 +MAXPOST=0] ...    (under `timeout` and `prlimit`)
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list), CARCILATOR_TARGET_DIR,
#      LPDDR4MC_CARGO_TARGET (cargo target dir of the params tool), TMPDIR, CARGO_JOBS.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
R=$1; TCK=$2; RATE=$3; DEN=$4; OUT=$5
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/lp4e2e/tmp}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
for c in dfi-phy-carc lpddr4-mc-carc; do
  sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"
done
export CARGO_TARGET_DIR=${LPDDR4MC_CARGO_TARGET:-/mnt/bulk/carc-target/lp4e2e-cargo}
(cd "$HERE/crates/dfi-phy-carc" && taskset -c "$CPUS" cargo build -j"${CARGO_JOBS:-4}" --release --bin dfi_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/dfi_params" lpddr4 "$R" "$TCK" "$RATE" "$DEN" > "$OUT/dfi_params.svh"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/lp4e2e-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/dfi_ref" \
  "$HERE/rtl/dfi_ref/dfi_phy.sv" "$HERE/rtl/lpddr4_mc/lpddr4_mc_core.sv" "$HERE/rtl/lpddr4_mc/tb_lpddr4_mc.sv" \
  --rust-dep dfi-phy-carc="$HERE/crates/dfi-phy-carc" --rust-dep lpddr4-mc-carc="$HERE/crates/lpddr4-mc-carc"
