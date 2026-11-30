#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-LP4NVM testbench under Carcilator: generate the die shell (gen_shell.py) and the controller's parameter include
# (lpddr4x_nvm_params), then compile rtl/lpddr4x_nvm_ref_ctrl + the shell with crates/lpddr4x-nvm-carc as the foreign device model.
# Usage: tools/lpddr4x-nvm/build.sh <proto 0..3> <bl 16|32> <density Mbit> <data rate> <out dir> [-t <tCK ps>] [-G NAME=VAL ...] [-- extra carcilator args]
#   proto 0 Legacy, 1 Modified, 2 Modified + PRE-ACTIVATE, 3 NVR
# Run:   <out dir>/obj/Vtb [+NEG=<n>] [+NVM_STRICT] [+NVM_QUIET]   (under `timeout`)
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the generated
#      model links, and lpddr4x-nvm-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR, NVM_PARAMS_TARGET, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
PROTO=$1; BL=$2; DENS=$3; RATE=$4; OUT=$5; shift 5
TCK=""; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -t) TCK=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
if [ -z "$TCK" ]; then
  case "$RATE" in
    533) TCK=3750 ;; 1066) TCK=1875 ;; 1600) TCK=1250 ;; 2133) TCK=938 ;; 2667) TCK=750 ;; 3200) TCK=625 ;; 3733) TCK=536 ;; 4266) TCK=468 ;;
    *) echo "unknown data rate $RATE"; exit 2 ;;
  esac
fi
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/lp4nvm2}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/lpddr4x-nvm-carc/Cargo.toml.in" > "$HERE/crates/lpddr4x-nvm-carc/Cargo.toml"
# the parameter generator (a plain cargo build of the same crate)
export CARGO_TARGET_DIR=${NVM_PARAMS_TARGET:-/mnt/bulk/carc-target/lp4nvm2-params}
(cd "$HERE/crates/lpddr4x-nvm-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin lpddr4x_nvm_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/lpddr4x_nvm_params" "$PROTO" "$BL" "$DENS" "$RATE" "$TCK" > "$OUT/lpddr4x_nvm_params.svh"
python3 -I "$HERE/tools/lpddr4x-nvm/gen_shell.py" "$PROTO" "$BL" "$DENS" "$RATE" --tck "$TCK" -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-lp4nvm2}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/lpddr4x_nvm_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/lpddr4x_nvm_ref_ctrl/lpddr4x_nvm_ref_ctrl.sv" "$HERE/rtl/lpddr4x_nvm_ref_ctrl/tb_lpddr4x_nvm.sv" \
  --rust-dep lpddr4x-nvm-carc="$HERE/crates/lpddr4x-nvm-carc"
