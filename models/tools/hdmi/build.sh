#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one hdmi end-to-end testbench with Carcilator: generate the foreign-module declarations (gen_shell.py), compile them with the reference RTL (rtl/hdmi_ref) and
# crates/hdmi-carc as the foreign-module crate.
# Usage: tools/hdmi/build.sh <link|cec> <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 2 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: HDMI_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is hdmi-<name>), CARC (carcilator binary),
#      CARC_SRC (Carcilator source tree the binary was built from), CPUS (default 2), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
KIND=$1; NAME=$2; OUT=$3; shift 3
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
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/hdmi-carc/Cargo.toml.in" > "$HERE/crates/hdmi-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/hdmi/gen_shell.py" --out "$OUT/shell.sv"
RTL="$HERE/rtl/hdmi_ref"
case "$KIND" in
  link) FILES="$RTL/hdmi_src.sv $RTL/ddc_edid_reader.sv"; TB="$RTL/tb_hdmi.sv" ;;
  cec)  FILES="$RTL/cec_src.sv"; TB="$RTL/tb_cec.sv" ;;
  *) echo "kind must be link|cec"; exit 1 ;;
esac
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=2 CARCILATOR_CODEGEN=native
# one target dir per testbench (a dir shared by different designs handed back another design's binary)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${HDMI_TARGET_ROOT:-/mnt/bulk/carc-target}/${HDMI_TARGET_PREFIX:-hdmi}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/hdmi/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" $FILES "$TB" \
  --rust-dep hdmi-carc="$HERE/crates/hdmi-carc"
