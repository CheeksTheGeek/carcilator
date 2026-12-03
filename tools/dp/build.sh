#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one DisplayPort end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the reference RTL (rtl/dp_ref) and
# crates/dp-carc as the foreign-module crate.
# Usage: tools/dp/build.sh <name> <out dir> [-T dm] [-G PARAM=VAL ...] [-- extra carcilator args]   (-T dm: the DP++ dual-mode testbench rtl/dp_ref/tb_dm.sv; -T dpp: the same device with a TMDS stream through the adaptor into the HDMI sink, rtl/dp_ref/tb_dpp.sv + crates/hdmi-carc)
# Run:   taskset -c 2 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: DP_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is dp2-<name>),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS (default 2), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
GARGS=()
SRC=dp_src.sv; TB=tb_dp.sv; HDMI=
while [ $# -gt 0 ]; do
  case "$1" in
    -G) GARGS+=("-G$2"); shift 2 ;;
    -T) case "$2" in dm) SRC=dp_dm.sv; TB=tb_dm.sv ;; dpp) SRC=dp_dm.sv; TB=tb_dpp.sv; HDMI=1 ;; *) echo "unknown testbench $2"; exit 2 ;; esac; shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
# (rewritten only when it changes: parallel builds of other testbenches read this file)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/dp-carc/Cargo.toml.in" > "$HERE/crates/dp-carc/Cargo.toml.new.$$"
if cmp -s "$HERE/crates/dp-carc/Cargo.toml.new.$$" "$HERE/crates/dp-carc/Cargo.toml"; then rm -f "$HERE/crates/dp-carc/Cargo.toml.new.$$"; else mv "$HERE/crates/dp-carc/Cargo.toml.new.$$" "$HERE/crates/dp-carc/Cargo.toml"; fi
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/dp/gen_shell.py" --out "$OUT/shell.sv"
EXTRA=(); DEPS=()
if [ -n "$HDMI" ]; then
  # the HDMI transmitter and the HDMI sink model (crates/hdmi-carc) next to the DP++ device
  sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/hdmi-carc/Cargo.toml.in" > "$HERE/crates/hdmi-carc/Cargo.toml.new.$$"
  if cmp -s "$HERE/crates/hdmi-carc/Cargo.toml.new.$$" "$HERE/crates/hdmi-carc/Cargo.toml"; then rm -f "$HERE/crates/hdmi-carc/Cargo.toml.new.$$"; else mv "$HERE/crates/hdmi-carc/Cargo.toml.new.$$" "$HERE/crates/hdmi-carc/Cargo.toml"; fi
  python3 -I "$HERE/tools/hdmi/gen_shell.py" --out "$OUT/hdmi_shell.sv"
  EXTRA=("$OUT/hdmi_shell.sv" "$HERE/rtl/hdmi_ref/hdmi_src.sv")
  DEPS=(--rust-dep hdmi-carc="$HERE/crates/hdmi-carc")
fi
RTL="$HERE/rtl/dp_ref"
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=4 CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${DP_TARGET_ROOT:-/mnt/bulk/carc-target}/${DP_TARGET_PREFIX:-dp2}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/dp2}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" prlimit --as=34359738368 "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "-I$RTL" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "${EXTRA[@]}" "$RTL/$SRC" "$RTL/$TB" \
  --rust-dep dp-carc="$HERE/crates/dp-carc" "${DEPS[@]}"
