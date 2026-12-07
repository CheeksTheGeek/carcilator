#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-DDR2 testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter include
# (ddr2_params), then compile rtl/ddr2_ref_ctrl + the shell with crates/ddr2-carc as the foreign device model.
# Usage: tools/ddr2/build.sh <width 4|8|16> <speed bin e.g. DDR2-800E> <out dir> [-b <burst length 4|8>] [-d <density Mb>] [-t <tCK ps>]
#                            [-N <rtt ohm 0|50|75|150>] [-A <additive latency 0..5>] [-I <1 = interleaved bursts>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+DDR2_STRICT] [+NTXN=..] [+NEG=n] ...    (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, PD_EVERY, SR_EVERY, CLK_PS, PALL_PS, SKEW, HOT, TRACE, OCD_CAL).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the generated
#      model links, and ddr2-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR, DDR2_CARGO_TARGET (cargo target dir of
#      the params tool), TMPDIR, DDR2_SELF_PROFILE=1 (keep Carcilator's self-profile build).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
W=$1; BIN=$2; OUT=$3; shift 3
BL=4; DENS=1024; TCK=""; RN=75; AL=0; IL=0; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -b) BL=$2; shift 2 ;;
    -d) DENS=$2; shift 2 ;;
    -t) TCK=$2; shift 2 ;;
    -N) RN=$2; shift 2 ;;
    -A) AL=$2; shift 2 ;;
    -I) IL=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
if [ -z "$TCK" ]; then
  case "$BIN" in
    DDR2-400*) TCK=5000 ;; DDR2-533*) TCK=3750 ;; DDR2-667*) TCK=3000 ;; DDR2-800*) TCK=2500 ;; *) echo "unknown speed bin $BIN"; exit 2 ;;
  esac
fi
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ddr2}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr2-carc/Cargo.toml.in" > "$HERE/crates/ddr2-carc/Cargo.toml"
# the parameter generator (a plain cargo build of the same crate)
export CARGO_TARGET_DIR=${DDR2_CARGO_TARGET:-/mnt/bulk/carc-target/ddr2carc-cargo}
(cd "$HERE/crates/ddr2-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin ddr2_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/ddr2_params" "$W" "$DENS" "$BIN" "$TCK" "$BL" "$RN" "$AL" "$IL" > "$OUT/ddr2_params.svh"
python3 -I "$HERE/tools/ddr2/gen_shell.py" "$W" "$DENS" "$BIN" --tck "$TCK" --name ddr2_comp -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-ddr2carc}-$(basename "$OUT")}
SP=(--no-self-profile)
[ "${DDR2_SELF_PROFILE:-0}" = 1 ] && SP=()
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build "${SP[@]}" -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/ddr2_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/ddr2_ref_ctrl/ddr2_ref_ctrl.sv" "$HERE/rtl/ddr2_ref_ctrl/tb_ddr2.sv" \
  --rust-dep ddr2-carc="$HERE/crates/ddr2-carc"
