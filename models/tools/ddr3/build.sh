#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-DDR3 testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter include
# (ddr3_params), then compile rtl/ddr3_ref_ctrl + the shell with crates/ddr3-carc as the foreign device model.
# Usage: tools/ddr3/build.sh <width 4|8|16> <speed bin e.g. DDR3-1600K> <out dir> [-b <bl mode 0 BL8 | 1 OTF | 2 BC4>] [-d <density Mb>]
#                            [-t <tCK ps>] [-N <rtt_nom code>] [-W <rtt_wr code>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+DDR3_STRICT] [+NTXN=..] [+NEG=n] ...    (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, PD_EVERY, SR_EVERY, RESET_PS, CKE_PS, SKEW, HOT, TRACE).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the generated
#      model links, and ddr3-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR, DDR3_CARGO_TARGET (cargo target dir of
#      the params tool), TMPDIR, DDR3_SELF_PROFILE=1 (keep Carcilator's self-profile build).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
W=$1; BIN=$2; OUT=$3; shift 3
BL=1; DENS=2048; TCK=""; RN=1; RW=1; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -b) BL=$2; shift 2 ;;
    -d) DENS=$2; shift 2 ;;
    -t) TCK=$2; shift 2 ;;
    -N) RN=$2; shift 2 ;;
    -W) RW=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
if [ -z "$TCK" ]; then
  case "$BIN" in
    DDR3-800*) TCK=2500 ;; DDR3-1066*) TCK=1875 ;; DDR3-1333*) TCK=1500 ;; DDR3-1600*) TCK=1250 ;; DDR3-1866*) TCK=1070 ;;
    DDR3-2133*) TCK=938 ;; *) echo "unknown speed bin $BIN"; exit 2 ;;
  esac
fi
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ddr3}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr3-carc/Cargo.toml.in" > "$HERE/crates/ddr3-carc/Cargo.toml"
# the parameter generator (a plain cargo build of the same crate)
export CARGO_TARGET_DIR=${DDR3_CARGO_TARGET:-/mnt/bulk/carc-target/ddr3carc-cargo}
(cd "$HERE/crates/ddr3-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin ddr3_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/ddr3_params" "$W" "$DENS" "$BIN" "$TCK" "$BL" "$RN" "$RW" > "$OUT/ddr3_params.svh"
python3 -I "$HERE/tools/ddr3/gen_shell.py" "$W" "$DENS" "$BIN" --tck "$TCK" --name ddr3_comp -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-ddr3carc}-$(basename "$OUT")}
SP=(--no-self-profile)
[ "${DDR3_SELF_PROFILE:-0}" = 1 ] && SP=()
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build "${SP[@]}" -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/ddr3_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/ddr3_ref_ctrl/ddr3_ref_ctrl.sv" "$HERE/rtl/ddr3_ref_ctrl/tb_ddr3.sv" \
  --rust-dep ddr3-carc="$HERE/crates/ddr3-carc"
