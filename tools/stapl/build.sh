#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the Jam player end-to-end testbench with Carcilator: the foreign module crates/stapl-carc plays a .jam program against the SV
# JTAG TAP reference (rtl/periph_ref/jtag_tap.sv), with the periph JTAG monitor (periph-carc) on the pins.
# Usage: tools/stapl/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 1-2 timeout N <out dir>/obj/Vtb +JAM_FILE=<program.jam> [+JAM_INIT=name=value,...] [+JAM_EXPECT=n] [+FAULT=n]
# Env: STAPL_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target), CARC (carcilator binary),
#      CARC_SRC (Carcilator source tree the binary was built from: its crates/carcilator-rt is the runtime the generated model links, and
#      the stapl-carc / periph-carc crates must name the same one), CPUS, TMPDIR.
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
CPUS=${CPUS:-1-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
for c in periph-carc stapl-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/stapl/gen_shell.py" --out "$OUT/shell_jam.sv"
python3 -I "$HERE/tools/periph/gen_shell.py" --proto jtag --out "$OUT/shell_jtag.sv"
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native CARGO_BUILD_JOBS=2
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${STAPL_TARGET_ROOT:-/mnt/bulk/carc-target}/stapl-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/stapl/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell_jam.sv" "$OUT/shell_jtag.sv" "$HERE/rtl/periph_ref/jtag_tap.sv" "$HERE/rtl/stapl_ref/tb_jam.sv" \
  --rust-dep periph-carc="$HERE/crates/periph-carc" --rust-dep stapl-carc="$HERE/crates/stapl-carc"
