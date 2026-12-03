#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one usb2x tick-bench testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the
# reference RTL of the mode (rtl/usb2x_ref) and crates/usb-carc as the foreign-module crate.
# Usage: tools/usb2x/build.sh <name> <out dir> <rtl module> <rtl file> [-G PARAM=VAL ...]
# Run:   taskset -c LIST timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: USB_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is usb2x-<name>),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS (default 1-15,17-31), TMPDIR,
#      BUILD_JOBS (cargo jobs of the generated model, default 4).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; DUT=$3; RTLF=$4; shift 4
GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -G) GARGS+=("-G$2"); shift 2 ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usb-carc/Cargo.toml.in" > "$HERE/crates/usb-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/usb2x/gen_shell.py" --out "$OUT/shell.sv"
RTL="$HERE/rtl/usb2x_ref"
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=${BUILD_JOBS:-4} CARCILATOR_CODEGEN=native CARGO_PROFILE_RELEASE_DEBUG=0
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${USB_TARGET_ROOT:-/mnt/bulk/carc-target}/usb2x-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usb2x/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "-I$RTL" "${GARGS[@]}" "-DDUT=$DUT" \
  "$OUT/shell.sv" "$RTL/$RTLF" "$RTL/tb_usb2x.sv" \
  --rust-dep usb-carc="$HERE/crates/usb-carc"
