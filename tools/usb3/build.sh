#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one usb3 end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the reference RTL (rtl/usb3_ref) and
# crates/usb3-pipe-carc as the foreign-module crate.
# Usage: tools/usb3/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 2 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: TB (usb3 = the PIPE testbench, ssic = the RRAP testbench), USB3_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is usb3-<name>),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS (default 2), TMPDIR.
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
CPUS=${CPUS:-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usb3-pipe-carc/Cargo.toml.in" > "$HERE/crates/usb3-pipe-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
RTL="$HERE/rtl/usb3_ref"
if [ "${TB:-usb3}" = ssic ]; then SRCS=("$OUT/shell.sv" "$RTL/rrap.sv" "$RTL/tb_ssic.sv"); python3 -I "$HERE/tools/usb3/gen_shell.py" --ssic --out "$OUT/shell.sv"
else SRCS=("$OUT/shell.sv" "$RTL/pipe_serdes_codec.sv" "$RTL/usb3_dev_pipe.sv" "$RTL/usb3_hub.sv" "$RTL/tb_usb3.sv"); cp "$RTL/pipe_8b10b_tab.svh" "$OUT/"; python3 -I "$HERE/tools/usb3/gen_shell.py" --out "$OUT/shell.sv"; fi
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-1} CARCILATOR_CODEGEN=native
# one target dir per testbench (a dir shared by different designs handed back another design's binary)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${USB3_TARGET_ROOT:-/mnt/bulk/carc-target}/${USB3_TARGET_PREFIX:-usb3}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usb3/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "${SRCS[@]}" \
  --rust-dep usb3-pipe-carc="$HERE/crates/usb3-pipe-carc"
