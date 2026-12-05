#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one UFS end-to-end testbench with Carcilator: the foreign modules of crates/ufs-carc (host, device, link monitor) and the testbench of
# tools/ufs/gen_tb.py; with --user ref the device is the independent SystemVerilog reference rtl/ufs_ref/ufs_ref_dev.sv.
# Usage: tools/ufs/build.sh <name> <out dir> [--user model|ref] [--watchdog-ms N] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+UFS_SEED=n +UFS_DRVFAULT=.. +UFS_HCIFAULT=.. +UFS_DEVFAULT=.. +UFS_MIN +UFS_FASTPOWER +UFS_REV=3.1]
# Env: UFS_TARGET_ROOT (parent of the Carcilator target dirs, default /mnt/bulk/carc-target; the dir is ufs-<name>), CARC, CARC_SRC, CPUS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
USER=model
WD=300
while [ $# -gt 0 ]; do
  case "$1" in
    --user) USER=$2; shift 2 ;;
    --watchdog-ms) WD=$2; shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ufs-carc/Cargo.toml.in" > "$HERE/crates/ufs-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/ufs/gen_tb.py" --user "$USER" --out "$OUT" --watchdog-ms "$WD"
FILES=("$OUT/shell.sv")
[ "$USER" = ref ] && FILES+=("$HERE/rtl/ufs_ref/ufs_ref_dev.sv")
FILES+=("$OUT/tb.sv")
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=4 CARCILATOR_CODEGEN=native CARGO_PROFILE_RELEASE_DEBUG=0
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${UFS_TARGET_ROOT:-/mnt/bulk/carc-target}/ufs-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ufs/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "$@" \
  "${FILES[@]}" --rust-dep ufs-carc="$HERE/crates/ufs-carc"
