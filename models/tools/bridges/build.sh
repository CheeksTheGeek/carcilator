#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one bus-bridge end-to-end testbench with Carcilator: generate the shell and testbench (gen_shell.py), compile them with the reference
# RTL of the topology and the foreign-module crates (amba-carc plus the carc crate of the other bus).
# Usage: tools/bridges/build.sh <name> <out dir> <gen_shell.py options...>      (see gen_shell.py --help)
# Run:   <out dir>/obj/Vtb [+AMBA_SEED=n] [+WB_SEED=n] [+BR_FAULT=n]     (under `timeout`)
# Env: OBUS_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target), OBUS_TARGET_PREFIX (default
#      obus-br: the dir is <root>/<prefix>-<name>), CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from: its
#      crates/carcilator-rt is the runtime the generated model links, and every -carc crate must name the same one), CPUS (default 3), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
for c in amba-carc wishbone-carc avalon-carc tilelink-carc; do
  sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"
done
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/bridges/gen_shell.py" --out-dir "$OUT" "$@"
case " $* " in
  *" axi2wb "*) FILES="$HERE/rtl/wishbone_ref/wb_mem.sv"; DEPS="wishbone-carc" ;;
  *" wb2axi "*) FILES="$HERE/rtl/amba_ref/axi4_bram.sv"; DEPS="wishbone-carc" ;;
  *" axi2av "*) FILES="$HERE/rtl/avalon_ref/avm_mem.sv"; DEPS="avalon-carc" ;;
  *" av2axi "*) FILES="$HERE/rtl/amba_ref/axi4_bram.sv"; DEPS="avalon-carc" ;;
  *" axi2tl "*|*" axil2tl "*) FILES="$HERE/rtl/tilelink_ref/tl_mem.sv"; DEPS="tilelink-carc" ;;
  *" tl2axi "*|*" tl2axil "*|*" tl2axi5 "*) FILES="$HERE/rtl/amba_ref/axi4_bram.sv $HERE/rtl/amba_ref/axil_regs.sv"; DEPS="tilelink-carc" ;;
  *) echo "gen_shell.py options must contain --topology axi2wb|wb2axi|axi2av|av2axi|axi2tl|axil2tl|tl2axi|tl2axil"; exit 1 ;;
esac
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native CARGO_BUILD_JOBS=1
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${OBUS_TARGET_ROOT:-/mnt/bulk/carc-target}/${OBUS_TARGET_PREFIX:-obus-br}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/obus/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
DEPARGS=(--rust-dep amba-carc="$HERE/crates/amba-carc")
for d in $DEPS; do DEPARGS+=(--rust-dep "$d=$HERE/crates/$d"); done
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-MULTIDRIVEN -Wno-UNSIGNED \
  "$OUT/shell.sv" $FILES "$OUT/tb.sv" "${DEPARGS[@]}"
