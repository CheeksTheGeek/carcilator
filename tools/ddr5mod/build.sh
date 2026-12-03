#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one ddr5mod Carcilator testbench: generate the foreign-module declarations (tools/ddr5mod/gen_shell.py, and periph's I2C bus
# checker for the SPD5 testbench), compile them with the testbench of rtl/ddr5mod_ref and the foreign-module crates.
# Usage: tools/ddr5mod/build.sh <rcd|db|spd5> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c N prlimit --as=8589934592 -- timeout T <out dir>/obj/Vtb +SCRIPT=<file> [+PLUSARGS]
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS, TMPDIR,
#      D5M_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; dirs are d5mod-<kind>)
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
KIND=$1; OUT=$2; shift 2
GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
case "$KIND" in rcd|db|spd5) ;; *) echo "kind must be rcd, db or spd5"; exit 2 ;; esac
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr5mod-carc/Cargo.toml.in" > "$HERE/crates/ddr5mod-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/periph-carc/Cargo.toml.in" > "$HERE/crates/periph-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/ddr5mod/gen_shell.py" --out "$OUT/ddr5mod_shell.sv"
SHELLS=("$OUT/ddr5mod_shell.sv")
if [ "$KIND" = spd5 ]; then
  python3 -I "$HERE/tools/periph/gen_shell.py" --proto i2c --out "$OUT/periph_shell.sv"
  SHELLS+=("$OUT/periph_shell.sv")
fi
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${D5M_TARGET_ROOT:-/mnt/bulk/carc-target}/d5mod-$KIND}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/d5mod}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "${SHELLS[@]}" "$HERE/rtl/ddr5mod_ref/tb_$KIND.sv" \
  --rust-dep ddr5mod-carc="$HERE/crates/ddr5mod-carc" --rust-dep periph-carc="$HERE/crates/periph-carc"
