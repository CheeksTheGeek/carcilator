#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-LPDDR2 testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter include
# (lpddr2_params), then compile rtl/lpddr2_ref_ctrl + the shell with crates/lpddr2-carc as the foreign device model.
# Usage: tools/lpddr2/build.sh <S2|S4|NVM> <width 8|16|32> <density e.g. 4Gb> <bin 1066..200> <out dir> [-t <tCK ps>] [-s <speed 0|1|2>]
#        [-n <rdb bytes> <rb8> <nvm tRCD ps>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NEG=<n>] [+NTXN=<n>] [+LPDDR2_STRICT] [+LPDDR2_QUIET]   (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, PD_EVERY, SR_EVERY, TDQSCK_PS, TDQSQ_PS).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the generated
#      model links, and lpddr2-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR, LPDDR2_CARGO_TARGET, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
KIND=$1; WIDTH=$2; DENS=$3; BIN=$4; OUT=$5; shift 5
TCK=""; SPEED=1; NVMARGS=""; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -t) TCK=$2; shift 2 ;;
    -s) SPEED=$2; shift 2 ;;
    -n) NVMARGS="$2 $3 $4"; shift 4 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
if [ -z "$TCK" ]; then
  case "$BIN" in
    1066) TCK=1875 ;; 933) TCK=2150 ;; 800) TCK=2500 ;; 667) TCK=3000 ;; 533) TCK=3750 ;; 466) TCK=4300 ;; 400) TCK=5000 ;; 333) TCK=6000 ;; 266) TCK=7500 ;; 200) TCK=10000 ;;
    *) echo "unknown bin $BIN"; exit 2 ;;
  esac
fi
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/lpddr2b}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/lpddr2-carc/Cargo.toml.in" > "$HERE/crates/lpddr2-carc/Cargo.toml"
export CARGO_TARGET_DIR=${LPDDR2_CARGO_TARGET:-/mnt/bulk/carc-target/lpddr2b-params}
(cd "$HERE/crates/lpddr2-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin lpddr2_params 2>&1 | tail -3)
# shellcheck disable=SC2086
"$CARGO_TARGET_DIR/release/lpddr2_params" "$KIND" "$WIDTH" "$DENS" "$BIN" "$TCK" "$SPEED" $NVMARGS > "$OUT/lpddr2_params.svh"
python3 -I "$HERE/tools/lpddr2/gen_shell.py" "$KIND" "$WIDTH" "$DENS" "$BIN" --tck "$TCK" --name lpddr2_die -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-lpddr2b}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/lpddr2_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/lpddr2_ref_ctrl/lpddr2_phy.sv" "$HERE/rtl/lpddr2_ref_ctrl/lpddr2_ref_ctrl.sv" "$HERE/rtl/lpddr2_ref_ctrl/tb_lpddr2.sv" \
  --rust-dep lpddr2-carc="$HERE/crates/lpddr2-carc"
