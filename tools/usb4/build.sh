#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one USB4 end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py) and the register files of the three Routers (crates/usb4
# example mkcfg), compile them with the reference RTL (rtl/usb4_ref) and crates/usb4-carc as the foreign-module crate.
# Usage: tools/usb4/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   cd <out dir> && taskset -c 2 timeout N obj/Vtb [+PLUSARGS]      (the register files are read from the working directory)
# Env: USB4_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is usb4tr-<name>),
#      USB4_TARGET_PREFIX (default usb4tr; the dir is <root>/<prefix>-<name>),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS, TMPDIR, CARGO_TARGET_DIR (of the mkcfg build).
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
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usb4-carc/Cargo.toml.in" > "$HERE/crates/usb4-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=4 CARCILATOR_CODEGEN=native
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usb4tr}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/usb4tr}
export CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p "$TMPDIR"
case "$NAME" in
  long*) TOPO=long; ROUTERS="lhost ldev1 ldev2 ldev3"; TB=tb_usb4_long.sv ;;
  *) TOPO=short; ROUTERS="host dev1 dev2"; TB=tb_usb4.sv ;;
esac
python3 -I "$HERE/tools/usb4/gen_shell.py" --topo "$TOPO" --out "$OUT/shell.sv"
if [ "$TOPO" = long ]; then python3 -I "$HERE/tools/usb4/gen_tb_long.py" --out "$OUT/tb_long.sv"; cmp -s "$OUT/tb_long.sv" "$HERE/rtl/usb4_ref/tb_usb4_long.sv" || { echo "rtl/usb4_ref/tb_usb4_long.sv is not what gen_tb_long.py generates"; exit 1; }; fi
for r in $ROUTERS; do
  (cd "$HERE" && taskset -c "$CPUS" cargo run -q -j4 --release -p usb4 --example mkcfg -- "$r" "$OUT" > /dev/null)
done
RTL="$HERE/rtl/usb4_ref"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${USB4_TARGET_ROOT:-/mnt/bulk/carc-target}/${USB4_TARGET_PREFIX:-usb4tr}-$NAME}
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$RTL/usb4_router.sv" "$RTL/$TB" \
  --rust-dep usb4-carc="$HERE/crates/usb4-carc"
