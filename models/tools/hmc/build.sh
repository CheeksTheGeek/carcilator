#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one HMC end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the reference RTL (rtl/hmc_ref) and
# crates/hmc-carc as the foreign-module crate.
# Usage: tools/hmc/build.sh <testbench stem in rtl/hmc_ref, e.g. tb_hmc> <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 2 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: HMC_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is <HMC_TARGET_PREFIX default hmc2>-<name>), CARC (carcilator
#      binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS (default 2), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
TBN=$1; NAME=$2; OUT=$3; shift 3
GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/hmc-carc/Cargo.toml.in" > "$HERE/crates/hmc-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/hmc/gen_shell.py" --out "$OUT/shell.sv"
RTL="$HERE/rtl/hmc_ref"
TB="$RTL/$TBN.sv"
[ -f "$TB" ] || { echo "no testbench $TB"; exit 1; }
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=2 CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${HMC_TARGET_ROOT:-/mnt/bulk/carc-target}/${HMC_TARGET_PREFIX:-hmc2}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/hmc2/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$RTL" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$RTL/hmc_phy.sv" "$RTL/hmc_link.sv" "$RTL/hmc_cube.sv" "$TB" \
  --rust-dep hmc-carc="$HERE/crates/hmc-carc"
