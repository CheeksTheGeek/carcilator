#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-LPDDR1 testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter include
# (lpddr1_params), then compile rtl/lpddr1_ref_ctrl + the shell with crates/lpddr1-carc as the foreign device model.
# Usage: tools/lpddr1/build.sh <width 16|32> <density Mb> <grade 0..4 (LPDDR200..LPDDR400)> <bin 0|1 (3-3-3|3-4-4)> <out dir> [-t <tCK ps>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NEG=<n>] [+NTXN=<n>] [+LPDDR1_STRICT] [+LPDDR1_QUIET] [+TRACE]   (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, PD_EVERY, SR_EVERY, DPD_EVERY, CS_EVERY, MRS_EVERY, SRR_EVERY, HOT_FROM, DQSS_D, LONG, CL0, BL0, TDQSCK_PS).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the generated
#      model links, and lpddr1-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR, LPDDR1_CARGO_TARGET, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
WIDTH=$1; DENS=$2; GRADE=$3; BIN=$4; OUT=$5; shift 5
TCK=""; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -t) TCK=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
NAMES=(LPDDR200 LPDDR266 LPDDR333 LPDDR370 LPDDR400)
NOM=(10000 7500 6000 5400 5000)
[ -n "$TCK" ] || TCK=${NOM[$GRADE]}
BINNAME=3-3-3; [ "$BIN" = 1 ] && BINNAME=3-4-4
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/lpddr1b}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/lpddr1-carc/Cargo.toml.in" > "$HERE/crates/lpddr1-carc/Cargo.toml"
# the parameter generator (a plain cargo build of the same crate)
export CARGO_TARGET_DIR=${LPDDR1_CARGO_TARGET:-/mnt/bulk/carc-target/lpddr1b-params}
(cd "$HERE/crates/lpddr1-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin lpddr1_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/lpddr1_params" "$WIDTH" "$DENS" "$GRADE" "$BIN" "$TCK" > "$OUT/lpddr1_params.svh"
python3 -I "$HERE/tools/lpddr1/gen_shell.py" "$WIDTH" "$DENS" "${NAMES[$GRADE]}" --bin "$BINNAME" --tck "$TCK" --name lpddr1_dev -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-lpddr1b}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/lpddr1_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/lpddr1_ref_ctrl/lpddr1_ref_ctrl.sv" "$HERE/rtl/lpddr1_ref_ctrl/tb_lpddr1.sv" \
  --rust-dep lpddr1-carc="$HERE/crates/lpddr1-carc"
