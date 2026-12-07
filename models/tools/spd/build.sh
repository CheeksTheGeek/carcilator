#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one SPD end-to-end testbench with Carcilator: generate the foreign-module declarations (tools/spd/gen_shell.py for the SPD device and
# host, tools/periph/gen_shell.py for periph's I2C bus checker), compile them with the reference RTL host (rtl/spd_ref_host) and the two
# foreign-module crates (crates/spd-carc, crates/periph-carc).
# Usage: tools/spd/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c N timeout T <out dir>/obj/Vtb [+PLUSARGS]
# Env: SPD_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target), CARC (carcilator binary),
#      CARC_SRC (Carcilator source tree the binary was built from: its crates/carcilator-rt is the runtime the generated model links),
#      CPUS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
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
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/spd-carc/Cargo.toml.in" > "$HERE/crates/spd-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/periph-carc/Cargo.toml.in" > "$HERE/crates/periph-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/spd/gen_shell.py" --out "$OUT/spd_shell.sv"
python3 -I "$HERE/tools/periph/gen_shell.py" --proto i2c --out "$OUT/periph_shell.sv"
RTL="$HERE/rtl/spd_ref_host"
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${SPD_TARGET_ROOT:-/mnt/bulk/carc-target}/${SPD_TARGET_PREFIX:-spd}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/spd}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/spd_shell.sv" "$OUT/periph_shell.sv" "$RTL/spd_ref_host.sv" "$RTL/tb_spd.sv" \
  --rust-dep spd-carc="$HERE/crates/spd-carc" --rust-dep periph-carc="$HERE/crates/periph-carc"
