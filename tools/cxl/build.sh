#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one cxl end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the reference RTL (rtl/cxl_ref) and
# crates/cxl-carc as the foreign-module crate.
# Usage: tools/cxl/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 2 prlimit --as=8589934592 -- timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: CXL_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is cxl4-<name>),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS (default 1-15,17-31), TMPDIR.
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
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/cxl-carc/Cargo.toml.in" > "$HERE/crates/cxl-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/cxl/gen_shell.py" --out "$OUT/shell.sv"
RTL="$HERE/rtl/cxl_ref"
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4} CARCILATOR_CODEGEN=native
# one target dir per testbench (a dir shared by different designs handed back another design's binary)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${CXL_TARGET_ROOT:-/mnt/bulk/carc-target}/cxl4-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/cxl4/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# CXL_TB=rr: the Rust model on both sides (tb_rr.sv); default: Rust host + RTL device
if [ "${CXL_TB:-}" = rr ]; then TOPFILE=tb_rr; FILES="$RTL/tb_rr.sv"; elif [ "${CXL_TB:-}" = sw ]; then TOPFILE=tb_sw; FILES="$RTL/cxl_swdec.sv $RTL/tb_sw.sv"; elif [ "${CXL_TB:-}" = gcmkat ]; then TOPFILE=tb_gcmkat; FILES="$RTL/tb_gcmkat.sv"; else FILES="$RTL/cxl_dev.sv $RTL/tb_cxl.sv"; fi
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" +incdir+"$RTL" $FILES \
  --rust-dep cxl-carc="$HERE/crates/cxl-carc"
