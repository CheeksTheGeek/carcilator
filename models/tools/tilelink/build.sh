#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one TileLink end-to-end testbench with Carcilator: generate the shell and testbench (gen_shell.py), compile them with the reference
# RTL (rtl/tilelink_ref) and crates/tilelink-carc as the foreign-module crate.
# Usage: tools/tilelink/build.sh <name> <out dir> <gen_shell.py options...>      (see gen_shell.py --help)
# Run:   <out dir>/obj/Vtb [+TL_SEED=n] [+TL_OPS=n] [+TL_FAULT=n]     (under `timeout`)
# Env: OBUS_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target), OBUS_TARGET_PREFIX (default
#      obus-tl: the dir is <root>/<prefix>-<name>), CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from: its
#      crates/carcilator-rt is the runtime the generated model links, and tilelink-carc must name the same one), CPUS (default 3), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
for c in amba-carc tilelink-carc; do sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"; done
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/tilelink/gen_shell.py" --out-dir "$OUT" "$@"
RTL="$HERE/rtl/tilelink_ref"
case " $* " in
  *" ul_mem "*|*" uh_mem "*)  FILES="$RTL/tl_mem.sv $RTL/tl_mem_q.sv" ;;
  *" coh_rtl "*)               FILES="$RTL/tl_c_cache.sv" ;;
  *" ul_model "*|*" uh_model "*|*" coh_model "*|*" xbar_ul "*|*" xbar_uh "*|*" coh_hier "*) FILES="" ;;
  *) echo "gen_shell.py options must contain --topology ul_mem|uh_mem|ul_model|uh_model|coh_model|coh_rtl|xbar_ul|xbar_uh|coh_hier"; exit 1 ;;
esac
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native CARGO_BUILD_JOBS=1
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${OBUS_TARGET_ROOT:-/mnt/bulk/carc-target}/${OBUS_TARGET_PREFIX:-obus-tl}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/obus/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-MULTIDRIVEN -Wno-UNSIGNED \
  "$OUT/shell.sv" $FILES "$OUT/tb.sv" \
  --rust-dep tilelink-carc="$HERE/crates/tilelink-carc"
