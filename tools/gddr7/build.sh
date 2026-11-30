#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-GDDR7 testbench under Carcilator: generate the channel shell (gen_shell.py) and the controller's parameter include
# (gddr7_params), then compile rtl/gddr7_ref_ctrl + the shell with crates/gddr7-carc as the foreign device model and codec.
# Usage: tools/gddr7/build.sh <density Gb> <tWCK ps> <out dir> [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NEG=<id>] [+NTXN=..] [+GDDR7_STRICT]    (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, NEG, PD_EVERY, SR_EVERY, RESET_PS); run time: +NEG=<id> / +NTXN=<n> plusargs are NOT read by
# the testbench (it is parameterised), so a negative run is a separate build: tools/gddr7/run_all.sh builds one model per (density, rate) and
# rebuilds only the NEG parameter for the negative runs.
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list, default 1-15,17-31),
#      CARCILATOR_TARGET_DIR, GDDR7_CARGO_TARGET (cargo target dir of the params tool), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
DENS=$1; TWCK=$2; OUT=$3; shift 3
GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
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
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/gd7}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/gddr7-carc/Cargo.toml.in" > "$HERE/crates/gddr7-carc/Cargo.toml"
export CARGO_TARGET_DIR=${GDDR7_CARGO_TARGET:-/mnt/bulk/carc-target/gd7-cargo}
(cd "$HERE/crates/gddr7-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin gddr7_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/gddr7_params" "$DENS" "$TWCK" > "$OUT/gddr7_params.svh"
python3 -I "$HERE/tools/gddr7/gen_shell.py" --density "$DENS" --twck "$TWCK" --name gddr7_chan -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-gd7}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/gddr7_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/gddr7_ref_ctrl/tb_gddr7.sv" \
  --rust-dep gddr7-carc="$HERE/crates/gddr7-carc"
