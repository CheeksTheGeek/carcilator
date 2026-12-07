#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-DFI testbench of one memory under Carcilator: the SV DFI controller (rtl/dfi_ref/tb_dfi_<mem>.sv) drives the PHY foreign module
# (rtl/dfi_ref/dfi_phy.sv, crates/dfi-phy-carc: PHY + device model + DFI checker + device checker).
# Usage: tools/dfi/build.sh <mem ddr5|lpddr5|lpddr6> <config args of dfi_params...> <out dir>     e.g.  tools/dfi/build.sh ddr5 8 16 4800 B out
# Run:   <out dir>/obj/Vtb [+NEG=<n>] [+NTXN=..]    (under `timeout`)
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list), CARCILATOR_TARGET_DIR,
#      DFI_CARGO_TARGET (cargo target dir of the params tool), TMPDIR, CARGO_JOBS.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
MEM=$1; shift
OUT=${!#}
ARGS=("${@:1:$#-1}")
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/dfi3}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/dfi-phy-carc/Cargo.toml.in" > "$HERE/crates/dfi-phy-carc/Cargo.toml"
export CARGO_TARGET_DIR=${DFI_CARGO_TARGET:-/mnt/bulk/carc-target/dfi3-cargo}
(cd "$HERE/crates/dfi-phy-carc" && taskset -c "$CPUS" cargo build -j"${CARGO_JOBS:-4}" --release --bin dfi_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/dfi_params" "$MEM" "${ARGS[@]}" > "$OUT/dfi_params.svh"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/dfi3-$MEM-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/dfi_ref" \
  "$HERE/rtl/dfi_ref/dfi_phy.sv" "$HERE/rtl/dfi_ref/tb_dfi_$MEM.sv" \
  --rust-dep dfi-phy-carc="$HERE/crates/dfi-phy-carc"
