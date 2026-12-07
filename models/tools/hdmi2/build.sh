#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one hdmi2 end-to-end testbench with Carcilator: generate the foreign-module declarations (gen_shell.py), compile them with the reference RTL (rtl/hdmi2_ref and, for the
# link-level ones, rtl/hdmi_ref) and crates/hdmi2-carc as the foreign-module crate.
# Usage: tools/hdmi2/build.sh <kind> <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
#   kind = a file tools/hdmi2/kinds.d/<kind>.sh that sets FILES (the RTL sources, absolute) and TB (the testbench file); it may use $RTL1 (rtl/hdmi_ref) and $RTL2 (rtl/hdmi2_ref)
# Run:   taskset -c 2 prlimit --as=$((16*1024*1024*1024)) -- timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: HDMI2_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is <HDMI_TARGET_PREFIX>-<name>), HDMI_TARGET_PREFIX (default hdmi2),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS (default 2), TMPDIR.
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
[ -f "$HERE/tools/hdmi2/kinds.d/$KIND.sh" ] || { echo "no tools/hdmi2/kinds.d/$KIND.sh"; exit 1; }
for c in hdmi-carc hdmi2-carc; do
  sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"
done
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/hdmi2/gen_shell.py" --out "$OUT/shell.sv"
RTL2="$HERE/rtl/hdmi2_ref"; RTL1="$HERE/rtl/hdmi_ref"
FILES=""; TB=""
# shellcheck disable=SC1090
. "$HERE/tools/hdmi2/kinds.d/$KIND.sh"
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=2 CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${HDMI2_TARGET_ROOT:-/mnt/bulk/carc-target}/${HDMI_TARGET_PREFIX:-hdmi2}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/hdmi2/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" prlimit --as=$((24*1024*1024*1024)) -- "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" $FILES "$TB" \
  --rust-dep hdmi2-carc="$HERE/crates/hdmi2-carc"
