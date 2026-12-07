#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one usb end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the
# reference RTL (rtl/usb_ref) and crates/usb-carc as the foreign-module crate.
# Usage: tools/usb/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 2-3 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: USB_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is usb-<name>),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from: its crates/carcilator-rt is the runtime
#      the generated model links, and usb-carc must name the same one), CPUS (default 2-3), TMPDIR.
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
CPUS=${CPUS:-2-3}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usb-carc/Cargo.toml.in" > "$HERE/crates/usb-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/usb/gen_shell.py" --out "$OUT/shell.sv"
RTL="$HERE/rtl/usb_ref"
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=2 CARCILATOR_CODEGEN=native
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${USB_TARGET_ROOT:-/mnt/bulk/carc-target}/usb-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usb/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$RTL/usb_dev_utmi.sv" "$RTL/tb_usb.sv" \
  --rust-dep usb-carc="$HERE/crates/usb-carc"
