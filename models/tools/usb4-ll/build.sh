#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one usb4-ll end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the reference RTL (rtl/usb4_ll_ref) and
# crates/usb4-ll-carc as the foreign-module crate.
# Usage: tools/usb4-ll/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 1-15,17-31 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: U4L_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is <U4L_TARGET_PREFIX, default usb4ll>-<name>), BUILD_AS (address-space cap of the build, default 32 GiB),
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
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usb4-ll-carc/Cargo.toml.in" > "$HERE/crates/usb4-ll-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/usb4-ll/gen_shell.py" --out "$OUT/shell.sv"
RTL="$HERE/rtl/usb4_ll_ref"
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=4 CARCILATOR_CODEGEN=native CARGO_PROFILE_RELEASE_DEBUG=0
# one target dir per testbench (a dir shared by different designs handed back another design's binary)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${U4L_TARGET_ROOT:-/mnt/bulk/carc-target}/${U4L_TARGET_PREFIX:-usb4ll}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usb4ll/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
prlimit --as=${BUILD_AS:-34359738368} -- taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$RTL/usb4_ll_g4.sv" "$RTL/usb4_ll_ref.sv" "$RTL/tb_usb4_ll.sv" \
  --rust-dep usb4-ll-carc="$HERE/crates/usb4-ll-carc"
