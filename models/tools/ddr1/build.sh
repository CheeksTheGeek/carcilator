#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-DDR1 testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter include
# (ddr1_params), then compile rtl/ddr1_ref_ctrl + the shell with crates/ddr1-carc as the foreign device model.
# Usage: tools/ddr1/build.sh <width 4|8|16> <speed bin e.g. DDR400B> <out dir> [-b <burst length 2|4|8>] [-d <density Mb>] [-t <tCK ps>]
#                            [-c <CAS latency in half clocks: 4 = 2, 5 = 2.5, 6 = 3; 0 = the bin's first legal>] [-I <1 = interleaved bursts>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+DDR1_STRICT] [+NTXN=..] [+NEG=n] ...    (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, PD_EVERY, SR_EVERY, CLK_PS, SKEW, TRACE).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the generated
#      model links, and ddr1-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR, DDR1_CARGO_TARGET (cargo target dir of
#      the params tool), TMPDIR, DDR1_SELF_PROFILE=1 (keep Carcilator's self-profile build).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
W=$1; BIN=$2; OUT=$3; shift 3
BL=4; DENS=1024; TCK=""; CLX=0; IL=0; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -b) BL=$2; shift 2 ;;
    -d) DENS=$2; shift 2 ;;
    -t) TCK=$2; shift 2 ;;
    -c) CLX=$2; shift 2 ;;
    -I) IL=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
if [ -z "$TCK" ]; then
  case "$BIN" in
    DDR200*) TCK=10000 ;; DDR266*) TCK=7500 ;; DDR333*) TCK=6000 ;; DDR400*) TCK=5000 ;; *) echo "unknown speed bin $BIN"; exit 2 ;;
  esac
fi
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ddr1}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr1-carc/Cargo.toml.in" > "$HERE/crates/ddr1-carc/Cargo.toml"
# the parameter generator (a plain cargo build of the same crate)
export CARGO_TARGET_DIR=${DDR1_CARGO_TARGET:-/mnt/bulk/carc-target/ddr1carc-cargo}
(cd "$HERE/crates/ddr1-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin ddr1_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/ddr1_params" "$W" "$DENS" "$BIN" "$TCK" "$BL" "$IL" "$CLX" > "$OUT/ddr1_params.svh"
python3 -I "$HERE/tools/ddr1/gen_shell.py" "$W" "$DENS" "$BIN" --tck "$TCK" --name ddr1_comp -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-ddr1carc}-$(basename "$OUT")}
SP=(--no-self-profile)
[ "${DDR1_SELF_PROFILE:-0}" = 1 ] && SP=()
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build "${SP[@]}" -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/ddr1_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/ddr1_ref_ctrl/ddr1_ref_ctrl.sv" "$HERE/rtl/ddr1_ref_ctrl/tb_ddr1.sv" \
  --rust-dep ddr1-carc="$HERE/crates/ddr1-carc"
