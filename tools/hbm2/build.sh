#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-HBM2 testbench under Carcilator: generate the channel shell (gen_shell.py) and the controller's parameter include
# (hbm2_params), then compile rtl/hbm2_ref_ctrl + the shell with crates/hbm2-carc as the foreign device model.
# Usage: tools/hbm2/build.sh <grade x10: 10 16 20 24 28 32 36> <out dir> [-m pc|legacy] [-O <org index>] [-v 1|2] [-t <tCK ps>]
#                            [-f "<hbm2_params flags>"] [-o "<name=value;...>" model overrides] [-F "<cargo features of hbm2>"]
#                            [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NEG=<n>] ...    (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, NEG, PD_EVERY, SR_EVERY, MRS_EVERY, RESET_PS, INIT3_PS, REF_EVERY).
# -f passes flags to hbm2_params: --bl N --nobg --dbi-w 0|1 --dbi-r 0|1 --capar --dqpar-w --dqpar-r --pl N.
# tCK defaults to the bin's tCK(min) rounded up to a multiple of 4 ps (the UI is tCK/4 in whole picoseconds).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list, default 1-15,17-31),
#      CARCILATOR_TARGET_DIR, HBM2_CARGO_TARGET, TMPDIR, CARC_TAG.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
GRADE=$1; OUT=$2; shift 2
TCK=""; MODE=pc; ORG=2; VAR=2; FLAGS=""; OVR=""; FEAT=""; GARGS=(); TBF=""
while [ $# -gt 0 ]; do
  case "$1" in
    -m) MODE=$2; shift 2 ;;
    -O) ORG=$2; shift 2 ;;
    -v) VAR=$2; shift 2 ;;
    -t) TCK=$2; shift 2 ;;
    -f) FLAGS=$2; shift 2 ;;
    -o) OVR=$2; shift 2 ;;
    -F) FEAT=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    -T) TBF=$2; shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
if [ -z "$TCK" ]; then
  case "$GRADE" in
    10) TCK=2000 ;; 16) TCK=1252 ;; 20) TCK=1000 ;; 24) TCK=836 ;; 28) TCK=716 ;; 32) TCK=628 ;; 36) TCK=556 ;;
    *) echo "unknown grade $GRADE"; exit 2 ;;
  esac
fi
case "$MODE" in pc) PCM=1 ;; legacy) PCM=0 ;; *) echo "mode pc|legacy"; exit 2 ;; esac
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/hbm2b}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
FEATSTR=""
[ -n "$FEAT" ] && FEATSTR=", features = [\"$FEAT\"]"
sed -e "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" -e "s|@HBM2_FEATURES@|$FEATSTR|" "$HERE/crates/hbm2-carc/Cargo.toml.in" > "$HERE/crates/hbm2-carc/Cargo.toml"
export CARGO_TARGET_DIR=${HBM2_CARGO_TARGET:-/mnt/bulk/carc-target/hbm2b-carc-cargo}
(cd "$HERE/crates/hbm2-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin hbm2_params 2>&1 | tail -3)
OVRARGS=()
[ -n "$OVR" ] && OVRARGS=(--ovr "$OVR")
"$CARGO_TARGET_DIR/release/hbm2_params" "$VAR" "$PCM" "$ORG" "$GRADE" "$TCK" $FLAGS "${OVRARGS[@]}" > "$OUT/hbm2_params.svh"
python3 -I "$HERE/tools/hbm2/gen_shell.py" "$VAR" "$PCM" "$ORG" "$GRADE" "$TCK" "${OVRARGS[@]}" -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-hbm2b}-$(basename "$OUT")}
cd "$OUT"
if [ -n "$TBF" ]; then SRCS=("$OUT/shell.sv" "$HERE/$TBF"); else SRCS=("$OUT/shell.sv" "$HERE/rtl/hbm2_ref_ctrl/hbm2_ref_ctrl.sv" "$HERE/rtl/hbm2_ref_ctrl/tb_hbm2.sv"); fi
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/hbm2_ref_ctrl" "${GARGS[@]}" "$@" \
  "${SRCS[@]}" \
  --rust-dep hbm2-carc="$HERE/crates/hbm2-carc"
