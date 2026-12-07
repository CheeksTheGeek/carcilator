#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-GDDR5X testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter include (gddr5x_params),
# then compile rtl/gddr5x_ref_ctrl + the shell with crates/gddr5x-carc as the foreign device model.
# Usage: tools/gddr5x/build.sh <width 32|16> <mf 0|1> <density idx 0..4> <grade idx 0..4> <out dir> [-t <tCK ps>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NEG=<n>] [+NTXN=<n>] [+DBI=1] [+ABI=0] [+GDDR5X_STRICT]     (under `timeout`; modes and negatives are run time plusargs)
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list), CARCILATOR_TARGET_PREFIX (default
#      /mnt/bulk/carc-target/gddr5b-x-), GDDR5X_CARGO_TARGET (cargo target of the params tool), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
W=$1; MF=$2; DENS=$3; GRADE=$4; OUT=$5; shift 5
TCK=""; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -t) TCK=$2; shift 2 ;;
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
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/gddr5b}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/gddr5x-carc/Cargo.toml.in" > "$HERE/crates/gddr5x-carc/Cargo.toml"
export CARGO_TARGET_DIR=${GDDR5X_CARGO_TARGET:-/mnt/bulk/carc-target/gddr5b-x-params}
(cd "$HERE/crates/gddr5x-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin gddr5x_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/gddr5x_params" "$W" "$MF" "$DENS" "$GRADE" $TCK > "$OUT/gddr5x_params.svh"
TCKARG=""; [ -n "$TCK" ] && TCKARG="--tck $TCK"
python3 -I "$HERE/tools/gddr5x/gen_shell.py" "$W" "$MF" "$DENS" "$GRADE" $TCKARG -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${CARCILATOR_TARGET_PREFIX:-/mnt/bulk/carc-target/gddr5b-x-}$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/gddr5x_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/gddr5x_ref_ctrl/tb_gddr5x.sv" \
  --rust-dep gddr5x-carc="$HERE/crates/gddr5x-carc"
