#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one OpenCAPI end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the testbench and the SV reference device
# (rtl/opencapi_ref) and crates/opencapi-carc as the foreign-module crate.
# Usage: tools/opencapi/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 2 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: OC_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is ocapi2-e2e-<name>),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS (default 1-15,17-31), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
RTL="$HERE/rtl/opencapi_ref"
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
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/opencapi-carc/Cargo.toml.in" > "$HERE/crates/opencapi-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/opencapi/gen_shell.py" --out "$OUT/shell.sv"
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=4 CARCILATOR_CODEGEN=native CARGO_PROFILE_RELEASE_DEBUG=0
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${OC_TARGET_ROOT:-/mnt/bulk/carc-target}/${OC_LANE:-ocapi2}-e2e-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ocapi2/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$RTL/oc_phy.sv" "$RTL/oc_dlx.sv" "$RTL/oc_afu.sv" "$RTL/tb_oc.sv" \
  --rust-dep opencapi-carc="$HERE/crates/opencapi-carc"
