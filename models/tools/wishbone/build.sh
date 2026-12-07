#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one Wishbone end-to-end testbench with Carcilator: generate the shell and testbench (gen_shell.py), compile them with the reference
# RTL (rtl/wishbone_ref) and crates/wishbone-carc as the foreign-module crate.
# Usage: tools/wishbone/build.sh <name> <out dir> <gen_shell.py options...>      (see gen_shell.py --help)
# Run:   <out dir>/obj/Vtb [+WB_SEED=n] [+WB_CYCLES=n] [+WB_FAULT=n]     (under `timeout`)
# Env: OBUS_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target), OBUS_TARGET_PREFIX (default
#      obus-wb: the dir is <root>/<prefix>-<name>), CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from: its
#      crates/carcilator-rt is the runtime the generated model links, and wishbone-carc must name the same one), CPUS (default 3), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
for c in amba-carc wishbone-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
case " $* " in
  *" ic_shared "*|*" ic_xbar "*|*" ic_shared_rtl "*|*" ic_xbar_rtl "*) GEN=gen_ic.py ;;
  *) GEN=gen_shell.py ;;
esac
python3 -I "$HERE/tools/wishbone/$GEN" --out-dir "$OUT" "$@"
RTL="$HERE/rtl/wishbone_ref"
case " $* " in
  *" mem "*|*" ic_shared "*|*" ic_xbar "*)   FILES="$RTL/wb_mem.sv" ;;
  *" ic_shared_rtl "*) FILES="$RTL/wb_mem.sv $RTL/wb_arb.sv" ;;
  *" ic_xbar_rtl "*) FILES="$RTL/wb_mem.sv $RTL/wb_xbar.sv" ;;
  *" model "*) FILES="" ;;
  *) echo "gen_shell.py options must contain --topology mem|model (gen_ic.py: ic_shared|ic_xbar|ic_shared_rtl|ic_xbar_rtl)"; exit 1 ;;
esac
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native CARGO_BUILD_JOBS=1
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${OBUS_TARGET_ROOT:-/mnt/bulk/carc-target}/${OBUS_TARGET_PREFIX:-obus-wb}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/obus/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-MULTIDRIVEN -Wno-UNSIGNED \
  "$OUT/shell.sv" $FILES "$OUT/tb.sv" \
  --rust-dep wishbone-carc="$HERE/crates/wishbone-carc"
