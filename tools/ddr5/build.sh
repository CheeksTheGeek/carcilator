#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-DDR5 testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter include
# (ddr5_params), then compile rtl/ddr5_ref_ctrl + the shell with crates/ddr5-carc as the foreign device model.
# Usage: tools/ddr5/build.sh <width 4|8|16> <grade 3200..6400> <bin A|B|C> <out dir> [-d <density Gb, default 16>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NEG=<n>] [+NTXN=..] ...    (under `timeout`)
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list), CARCILATOR_TARGET_DIR,
#      DDR5_CARGO_TARGET (cargo target dir of the params tool), TMPDIR, CARGO_JOBS.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
W=$1; GRADE=$2; BIN=$3; OUT=$4; shift 4
DENS=16; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -d) DENS=$2; shift 2 ;;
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
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ddr5}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr5-carc/Cargo.toml.in" > "$HERE/crates/ddr5-carc/Cargo.toml"
export CARGO_TARGET_DIR=${DDR5_CARGO_TARGET:-/mnt/bulk/carc-target/ddr5-cargo}
(cd "$HERE/crates/ddr5-carc" && taskset -c "$CPUS" cargo build -j"${CARGO_JOBS:-2}" --release --bin ddr5_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/ddr5_params" "$W" "$DENS" "$GRADE" "$BIN" > "$OUT/ddr5_params.svh"
ECSCW=$(sed -n 's/.*P_ECS_CW = \([0-9]*\);/\1/p' "$OUT/ddr5_params.svh")
TCK=$(sed -n 's/.*P_TCK_PS = \([0-9]*\);/\1/p' "$OUT/ddr5_params.svh")
python3 -I "$HERE/tools/ddr5/gen_shell.py" "$W" "$DENS" "$GRADE" "$BIN" --tck "$TCK" --init-div 1000 --ppr-div 1000000 --ecs-cw "$ECSCW" --name ddr5_comp -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/ddr5-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/ddr5_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/ddr5_ref_ctrl/ddr5_ctrl.sv" "$HERE/rtl/ddr5_ref_ctrl/tb_ddr5.sv" \
  --rust-dep ddr5-carc="$HERE/crates/ddr5-carc"
