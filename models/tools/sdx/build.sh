#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one sdx end-to-end testbench with Carcilator: generate the foreign-module declarations (gen_shell.py), compile them with the
# testbench (rtl/sdx_ref) and crates/sdx-carc as the foreign-module crate.
# Usage: tools/sdx/build.sh <bus|sx|uhs2|hc|spi> <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c <cpus> timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: SDX_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; they are named sdx-<name>), CARC (carcilator
#      binary), CARC_SRC (Carcilator source tree the binary was built from: its crates/carcilator-rt is the runtime the generated model links, and
#      sdx-carc must name the same one), CPUS, TMPDIR, SDX_TB_EXTRA (extra SystemVerilog files compiled with the testbench).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
PROTO=$1; NAME=$2; OUT=$3; shift 3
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
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/sdx-carc/Cargo.toml.in" > "$HERE/crates/sdx-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
RTL="$HERE/rtl/sdx_ref"
case "$PROTO" in
  bus)  TB="$RTL/tb_sdx.sv"; FILES="" ;;
  sx)   TB="$RTL/tb_sx.sv"; FILES="" ;;
  uhs2) TB="$RTL/tb_uhs2.sv"; FILES="" ;;
  hc)   TB="$RTL/tb_hc.sv"; FILES="" ;;
  spi)  TB="$RTL/tb_spi.sv"; FILES="" ;;
  *) echo "protocol must be bus|sx|uhs2|hc|spi"; exit 1 ;;
esac
python3 -I "$HERE/tools/sdx/gen_shell.py" --out "$OUT/shell.sv" --proto "$PROTO"
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${SDX_TARGET_ROOT:-/mnt/bulk/carc-target}/sdx-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/sdx/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" $FILES ${SDX_TB_EXTRA:-} "$TB" \
  --rust-dep sdx-carc="$HERE/crates/sdx-carc"
