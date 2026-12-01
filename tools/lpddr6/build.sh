#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-LPDDR6 testbench under Carcilator: generate the controller's parameter include (lpddr6_params, from the model's own tables), then
# compile rtl/lpddr6_ref_ctrl with crates/lpddr6-carc as the foreign device model.
# Usage: tools/lpddr6/build.sh <density Gb> <tCK ps> <MR1 band> <out dir> [-v dbi|ecc|edc|mixa|mixb] [-G NAME=VAL ...] [-- extra carcilator args]
#   -v: data-path variant of the run (MR3 DBI / MR23 link ECC, see lpddr6_params)
#   e.g. tools/lpddr6/build.sh 16 2500 1 /mnt/bulk/carc-scratch-models/lp6/r1600
# Run:   <out dir>/obj/Vtb [+LPDDR6_STRICT] ...   (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, NEG, SEED, SR_EVERY, PD_EVERY).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list), CARCILATOR_TARGET_DIR,
#      LPDDR6_CARGO_TARGET (cargo target dir of the params tool), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
DENS=$1; TCK=$2; BAND=$3; OUT=$4; shift 4
GARGS=(); VAR=""
while [ $# -gt 0 ]; do
  case "$1" in
    -v) VAR=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/lp6}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/lpddr6-carc/Cargo.toml.in" > "$HERE/crates/lpddr6-carc/Cargo.toml"
export CARGO_TARGET_DIR=${LPDDR6_CARGO_TARGET:-/mnt/bulk/carc-target/lp6-params}
(cd "$HERE/crates/lpddr6-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin lpddr6_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/lpddr6_params" "$DENS" "$TCK" "$BAND" $VAR > "$OUT/lpddr6_params.svh"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/lp6-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/lpddr6_ref_ctrl" "${GARGS[@]}" "$@" \
  "$HERE/rtl/lpddr6_ref_ctrl/lpddr6_comp.sv" "$HERE/rtl/lpddr6_ref_ctrl/lpddr6_ctrl.sv" "$HERE/rtl/lpddr6_ref_ctrl/tb_lpddr6.sv" \
  --rust-dep lpddr6-carc="$HERE/crates/lpddr6-carc"
