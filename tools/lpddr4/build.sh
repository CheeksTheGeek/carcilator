#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-LPDDR4 testbench under Carcilator: generate the die shell (gen_shell.py) and the controller's parameter include
# (lpddr4_params), then compile rtl/lpddr4_ref_ctrl + the shell with crates/lpddr4-carc as the foreign device model.
# Usage: tools/lpddr4/build.sh <data rate 533..4267> <density Gb per channel> <channels 1|2> <out dir> [--byte] [-t <tCK ps>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NEG=<n>] [+NTXN=<n>] [+LPDDR4_STRICT] [+LPDDR4_QUIET]   (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, PD_EVERY, SR_EVERY, FSP_AT, TRAIN, SKEW, TDQSCK_PS).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the generated
#      model links, and lpddr4-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR, LPDDR4_CARGO_TARGET, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
RATE=$1; DENS=$2; CH=$3; OUT=$4; shift 4
TCK=""; GARGS=(); BYTE=0
while [ $# -gt 0 ]; do
  case "$1" in
    -t) TCK=$2; shift 2 ;;
    --byte) BYTE=1; shift ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
if [ -z "$TCK" ]; then
  case "$RATE" in
    533) TCK=3750 ;; 1066) TCK=1875 ;; 1600) TCK=1250 ;; 2133) TCK=938 ;; 2667) TCK=750 ;; 3200) TCK=625 ;; 3733) TCK=536 ;; 4267) TCK=468 ;;
    *) echo "unknown data rate $RATE"; exit 2 ;;
  esac
fi
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/lp4}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/lpddr4-carc/Cargo.toml.in" > "$HERE/crates/lpddr4-carc/Cargo.toml"
# the parameter generator (a plain cargo build of the same crate)
export CARGO_TARGET_DIR=${LPDDR4_CARGO_TARGET:-/mnt/bulk/carc-target/lp4-params}
(cd "$HERE/crates/lpddr4-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin lpddr4_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/lpddr4_params" "$DENS" "$RATE" "$TCK" "$CH" "$BYTE" > "$OUT/lpddr4_params.svh"
[ "$CH" = 2 ] && echo '`define LP4_CH2' >> "$OUT/lpddr4_params.svh"
BARG=(); [ "$BYTE" = 1 ] && BARG=(--byte)
python3 -I "$HERE/tools/lpddr4/gen_shell.py" "$DENS" "$RATE" --channels "$CH" --tck "$TCK" "${BARG[@]}" --name lpddr4_die -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-lp4}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/lpddr4_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/lpddr4_ref_ctrl/lpddr4_ref_ctrl.sv" "$HERE/rtl/lpddr4_ref_ctrl/tb_lpddr4.sv" \
  --rust-dep lpddr4-carc="$HERE/crates/lpddr4-carc"
