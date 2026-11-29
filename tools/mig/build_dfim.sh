#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build rtl/ddr4_mig/tb_dfi_master.sv: the attach-at-DFI shell ddr4_dfi_phy driven by an independent DFI master (the SV reference controller
# behind a DFI adapter) with eight x8 DDR4 components on the pins.
# Usage: tools/mig/build_dfim.sh <out dir> [-- extra carcilator args]      Run: <out dir>/obj/Vtb [+DDR4_PATH=fast] [+FAULT=1..4] [+NTXN=..]
# Env: as tools/mig/build.sh (CARC, CARC_SRC, CPUS, CARCILATOR_TARGET_DIR, TMPDIR), DDR4_CARGO_TARGET.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT=$1; shift
[ "${1:-}" = "--" ] && shift
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/dfi/tmp}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr4-carc/Cargo.toml.in" > "$HERE/crates/ddr4-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr4-mig-carc/Cargo.toml.in" > "$HERE/crates/ddr4-mig-carc/Cargo.toml"
export CARGO_TARGET_DIR=${DDR4_CARGO_TARGET:-/mnt/bulk/carc-target/ddr4carc-cargo}
(cd "$HERE/crates/ddr4-carc" && taskset -c "$CPUS" cargo build --release --bin ddr4_params 2>&1 | tail -1)
# the controller's parameters: x8 4 Gb DDR4-2666U, 750 ps, BL8 fixed (the DFI model moves BL8 bursts) (the shell's own device configuration)
"$CARGO_TARGET_DIR/release/ddr4_params" 8 4 DDR4-2666U 750 0 0 > "$OUT/ddr4_params.svh"
python3 -I "$HERE/tools/ddr4/gen_shell.py" 8 4 DDR4-2666U --tck 750 --name ddr4_comp -o "$OUT/comp.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-dfi}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -Wno-MULTIDRIVEN \
  -I"$HERE/rtl/ddr4_mig" -I"$OUT" -I"$HERE/rtl/ddr4_ref_ctrl" "$@" \
  "$OUT/comp.sv" "$HERE/rtl/ddr4_mig/ddr4_mig_cores.sv" "$HERE/rtl/ddr4_ref_ctrl/ddr4_ref_ctrl.sv" "$HERE/rtl/ddr4_mig/tb_dfi_master.sv" \
  --rust-dep ddr4-carc="$HERE/crates/ddr4-carc" --rust-dep ddr4-mig-carc="$HERE/crates/ddr4-mig-carc"
