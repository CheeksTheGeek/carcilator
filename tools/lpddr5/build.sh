#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-LPDDR5 testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter include
# (lpddr5_params), then compile rtl/lpddr5_ref_ctrl/tb_lpddr5.sv + the shell with crates/lpddr5-carc as the foreign device model.
# Usage: tools/lpddr5/build.sh <L5|L5X> <width 8|16> <grade Mbps> <tck ps> <ckr 2|4> <BG|B8|B16> <out dir> [-d <density Gb>]
#                              [-2 <tck2 ps> <ckr2> <org2>: the second operating point of the FSP switch test] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NTXN=..] [+TESTS=<hex>] [+FEAT=<hex>] [+NEG=<n>] ...    (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, INIT_DIV, CK_SKEW, RFM_IMT, RFM_MULT, TRDQ_PS).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list, default 1-15,17-31),
#      LPDDR5_CARGO_TARGET (cargo target dir of the params tool), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
KIND=$1; W=$2; GRADE=$3; TCK=$4; CKR=$5; ORG=$6; OUT=$7; shift 7
DENS=16; P2=(); GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -d) DENS=$2; shift 2 ;;
    -2) P2=("$2" "$3" "$4"); shift 4 ;;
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
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/lp5}
export CARGO_BUILD_JOBS=2
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/lpddr5-carc/Cargo.toml.in" > "$HERE/crates/lpddr5-carc/Cargo.toml"
export CARGO_TARGET_DIR=${LPDDR5_CARGO_TARGET:-/mnt/bulk/carc-target/lp5-cargo}
(cd "$HERE/crates/lpddr5-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin lpddr5_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/lpddr5_params" "$KIND" "$W" "$DENS" "$GRADE" "$TCK" "$CKR" "$ORG" "${P2[@]}" > "$OUT/lpddr5_params.svh"
python3 -I "$HERE/tools/lpddr5/gen_shell.py" "$W" "$DENS" "$KIND" "$GRADE" --tck "$TCK" --name lpddr5_comp -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-lp5}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/lpddr5_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/lpddr5_ref_ctrl/tb_lpddr5.sv" \
  --rust-dep lpddr5-carc="$HERE/crates/lpddr5-carc"
