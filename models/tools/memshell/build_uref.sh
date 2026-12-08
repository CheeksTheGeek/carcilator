#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the Versal NoC DDRMC user refresh shell testbench under Carcilator: the port-exact shell (tools/memshell/gen_shell.py versal_noc_uref), rtl/versal_uref (the foreign core
# declaration, the testbench and its SV reference) and the foreign-module crate ddr4-mig-carc (uref.rs over crates/versal-uref).
# Usage: tools/memshell/build_uref.sh <out dir> [-- extra carcilator args]      Run: <out dir>/obj/Vtb [+UR_FAULT=n] [+SEED=n] [+CYCLES=n]
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list, default 3), CARC_TAG (target dir prefix, default memshell), TMPDIR.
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
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr4-mig-carc/Cargo.toml.in" > "$HERE/crates/ddr4-mig-carc/Cargo.toml"
python3 -I "$HERE/tools/memshell/gen_shell.py" versal_noc_uref -o "$OUT/ddrmc_uref.sv"
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-memshell}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -Wno-MULTIDRIVEN \
  "$@" \
  "$HERE/rtl/versal_uref/uref_core.sv" "$OUT/ddrmc_uref.sv" "$HERE/rtl/versal_uref/tb_uref.sv" \
  --rust-dep ddr4-mig-carc="$HERE/crates/ddr4-mig-carc"
