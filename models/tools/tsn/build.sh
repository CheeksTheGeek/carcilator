#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one TSN end-to-end testbench with Carcilator: generate the foreign-module declarations and the scenario include (gen_shell.py), compile them with the reference RTL
# (rtl/tsn_ref) and crates/tsn-carc as the foreign-module crate.
# Usage: tools/tsn/build.sh <testbench file stem in rtl/tsn_ref, e.g. tb_port> <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 2 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: TSN_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is <TSN_TARGET_PREFIX default tsn>-<name>), CARC (carcilator
#      binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS (default 2), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
TBN=$1; NAME=$2; OUT=$3; shift 3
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
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/tsn-carc/Cargo.toml.in" > "$HERE/crates/tsn-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/tsn/gen_shell.py" --out "$OUT/shell.sv" --sched "$OUT/tsn_sched.svh"
RTL="$HERE/rtl/tsn_ref"
TB="$RTL/$TBN.sv"
[ -f "$TB" ] || { echo "no testbench $TB"; exit 1; }
FILES=$(ls "$RTL"/tsn_*.sv 2>/dev/null | tr '\n' ' ')
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=2 CARCILATOR_CODEGEN=native
# one target dir per testbench (a dir shared by different designs handed back another design's binary)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${TSN_TARGET_ROOT:-/mnt/bulk/carc-target}/${TSN_TARGET_PREFIX:-tsn}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/tsn/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$RTL" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" $FILES "$TB" \
  --rust-dep tsn-carc="$HERE/crates/tsn-carc"
