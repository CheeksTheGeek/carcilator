#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one UCIe end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the reference module (rtl/ucie_ref) and
# crates/ucie-carc as the foreign-module crate.
# Usage: tools/ucie/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   cd <out dir> && prlimit --as=8589934592 -- timeout N taskset -c 1 obj/Vtb [+PLUSARGS]
# Env: UCIE_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is ucie2-<name>),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS, TMPDIR, CARGO_TARGET_DIR.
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
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ucie-carc/Cargo.toml.in" > "$HERE/crates/ucie-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=4 CARCILATOR_CODEGEN=native
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ucie2}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/ucie2}
export CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p "$TMPDIR"
python3 -I "$HERE/tools/ucie/gen_shell.py" --out "$OUT/shell.sv"
RTL="$HERE/rtl/ucie_ref"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${UCIE_TARGET_ROOT:-/mnt/bulk/carc-target}/${UCIE_TAG:-ucie2}-$NAME}
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" -I"$RTL" \
  "$OUT/shell.sv" "$RTL/ucie_die.sv" "$RTL/tb_ucie.sv" \
  --rust-dep ucie-carc="$HERE/crates/ucie-carc"
