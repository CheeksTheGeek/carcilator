#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-SPHBM4 testbench under Carcilator: generate the quad-channel shell (gen_shell.py) and the controllers' parameter include
# (sphbm4_params), then compile rtl/sphbm4_ref_ctrl + the shell with crates/sphbm4-carc as the foreign device model.
# Usage: tools/sphbm4/build.sh <bin 0..4> <wck period fs> <height 4|8|12|16> <die Gb 24|32> <out dir> [-a <aw_l 1|2>]
#                              [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+SPHBM4_STRICT] [+NTXN=..] [+NEG=..] ...    (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, NEG, PD_EVERY, SR_EVERY, REF_MODE, MD, INIT_SCALE_PPM ...).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the generated model
#      links, and sphbm4-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR, SPHBM4_CARGO_TARGET (cargo target dir of the params
#      tool), SPHBM4_TARGET_PREFIX (prefix of the per-build Carcilator target dirs), TMPDIR, CARGO_JOBS (default 2).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
BIN=$1; PER=$2; HT=$3; DIE=$4; OUT=$5; shift 5
AW=1; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -a) AW=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
JOBS=${CARGO_JOBS:-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/sphbm4b}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/sphbm4-carc/Cargo.toml.in" > "$HERE/crates/sphbm4-carc/Cargo.toml"
export CARGO_TARGET_DIR=${SPHBM4_CARGO_TARGET:-/mnt/bulk/carc-target/sphbm4b-cargo}
(cd "$HERE/crates/sphbm4-carc" && taskset -c "$CPUS" cargo build -j"$JOBS" --release --bin sphbm4_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/sphbm4_params" "$BIN" "$PER" "$HT" "$DIE" "$AW" > "$OUT/sphbm4_params.svh"
python3 -I "$HERE/tools/sphbm4/gen_shell.py" --quad a --name sphbm4_quad -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${SPHBM4_TARGET_PREFIX:-sphbm4b}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/sphbm4_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/sphbm4_ref_ctrl/sphbm4_ref_ctrl.sv" "$HERE/rtl/sphbm4_ref_ctrl/sphbm4_phy.sv" "$HERE/rtl/sphbm4_ref_ctrl/tb_sphbm4.sv" \
  --rust-dep sphbm4-carc="$HERE/crates/sphbm4-carc"
