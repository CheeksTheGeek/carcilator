#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one xSPI end-to-end testbench with Carcilator: generate the foreign-module declarations (gen_shell.py), compile them with the
# reference RTL (rtl/xspi_ref) and crates/xspi-carc as the foreign-module crate.
# Usage: tools/xspi/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 1-7 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: XSPI_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target), CARC, CARC_SRC (Carcilator
#      source tree the binary was built from), CPUS, TMPDIR.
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
CPUS=${CPUS:-1-7,17-23}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/xspi-carc/Cargo.toml.in" > "$HERE/crates/xspi-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/xspi/gen_shell.py" --out "$OUT/shell.sv"
python3 -I "$HERE/tools/xspi/gen_sfdp.py" --out "$OUT/sfdp.hex"
RTL="$HERE/rtl/xspi_ref"
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
# one target dir per testbench: a dir shared by different designs handed back another design's binary
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${XSPI_TARGET_ROOT:-/mnt/bulk/carc-target}/${XSPI_TARGET_PFX:-xspi-}$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/flash-xspi/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$RTL/xspi_target_ref.sv" "$RTL/xspi_ctrl_ref.sv" "$RTL/tb_xspi.sv" \
  --rust-dep xspi-carc="$HERE/crates/xspi-carc"
