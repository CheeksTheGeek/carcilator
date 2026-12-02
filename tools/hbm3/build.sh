#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-HBM3 testbench under Carcilator: generate the channel shell (gen_shell.py) and the controller's parameter include
# (hbm3_params), then compile rtl/hbm3_ref_ctrl + the shell with crates/hbm3-carc as the foreign device model.
# Usage: tools/hbm3/build.sh <rate x10: 48 52 56 60 64 68 72 76 80> <out dir> [-t <tCK ps>] [-d <die Gb>] [-s <stack high>] [-f "<hbm3_params flags>"]
#                            [-T <standalone testbench, e.g. rtl/hbm3_ref_ctrl/tb_hbm3_lb.sv: built without the reference controller>]
#                            [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NEG=<n>] ...    (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, NEG, PD_EVERY, SR_EVERY, MRS_EVERY, RESET_PS, INIT3_PS, REF_EVERY_PS).
# -f passes flags to hbm3_params: --pl N --wl N --rl N --wdbi --rdbi --wpar --rpar --capar --md --sevr --ecsref.
# tCK defaults to the bin's tCK(min) rounded up to a multiple of 4 ps (the UI is tCK/4 in whole picoseconds).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the
#      generated model links), CPUS (taskset list, default 1-15,17-31), CARCILATOR_TARGET_DIR, HBM3_CARGO_TARGET, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
RATE=$1; OUT=$2; shift 2
TCK=""; DIE=16; HIGH=8; FLAGS=""; GARGS=(); TBF=""
while [ $# -gt 0 ]; do
  case "$1" in
    -t) TCK=$2; shift 2 ;;
    -d) DIE=$2; shift 2 ;;
    -s) HIGH=$2; shift 2 ;;
    -f) FLAGS=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    -T) TBF=$2; shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
if [ -z "$TCK" ]; then
  case "$RATE" in
    48) TCK=836 ;; 52) TCK=772 ;; 56) TCK=716 ;; 60) TCK=668 ;; 64) TCK=628 ;; 68) TCK=588 ;; 72) TCK=556 ;; 76) TCK=528 ;; 80) TCK=500 ;;
    *) echo "unknown rate $RATE"; exit 2 ;;
  esac
fi
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/hbm3}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/hbm3-carc/Cargo.toml.in" > "$HERE/crates/hbm3-carc/Cargo.toml"
export CARGO_TARGET_DIR=${HBM3_CARGO_TARGET:-/mnt/bulk/carc-target/hbm3-carc-cargo}
(cd "$HERE/crates/hbm3-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin hbm3_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/hbm3_params" "$RATE" "$TCK" "$DIE" "$HIGH" $FLAGS > "$OUT/hbm3_params.svh"
python3 -I "$HERE/tools/hbm3/gen_shell.py" "$RATE" "$TCK" "$DIE" "$HIGH" -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-hbm3}-$(basename "$OUT")}
cd "$OUT"
if [ -n "$TBF" ]; then SRCS=("$OUT/shell.sv" "$HERE/$TBF"); else SRCS=("$OUT/shell.sv" "$HERE/rtl/hbm3_ref_ctrl/hbm3_ref_ctrl.sv" "$HERE/rtl/hbm3_ref_ctrl/tb_hbm3.sv"); fi
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/hbm3_ref_ctrl" "${GARGS[@]}" "$@" \
  "${SRCS[@]}" \
  --rust-dep hbm3-carc="$HERE/crates/hbm3-carc"
