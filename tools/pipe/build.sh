#!/bin/bash
# Build the PIPE shell end-to-end testbench with Carcilator: generate the shell (gen_shell.py), compile it with the SystemVerilog MAC
# (rtl/pipe_ref/pipe_mac.sv) and the testbench, with crates/pcie-pipe-carc as the foreign module.
# Usage: tools/pipe/build.sh <out dir> <max rate 0|1> <pclk mode in|out> [extra carcilator args...]
# Run:   <out dir>/obj/Vtb [+PIPE_MAC_FAULT=<n>] [+PIPE_PHY_FAULT=<name>] [+PIPE_SKP_ADJUST=<-1|1>]
# Env: PIPE_LANES (1|4|8, default 1: the SystemVerilog MAC and the shell with that many lanes), PIPE_SKPINT (the MAC's SKP interval, default 1180),
#      PIPE_WIDTH (PHY data path 8|16|32, default 8: at 16 / 32 bits rtl/pipe_ref/pipe_width_adapter.sv packs the 8-bit symbols of each lane into words),
#      CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the
#      generated model links, and pcie-pipe-carc must name the same one), CPUS, PIPE_TARGET_ROOT, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT=$1; MAXR=$2; MODE=$3; shift 3
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-2-3}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie-pipe-carc/Cargo.toml.in" > "$HERE/crates/pcie-pipe-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie-pipe-rev-carc/Cargo.toml.in" > "$HERE/crates/pcie-pipe-rev-carc/Cargo.toml"
# the PIPE 7.1 checker is a separate proprietary foreign module that only observes the pins (rtl/pipe_ref/pipe71_mon.sv); no GPL crate links it
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pipe71-carc/Cargo.toml.in" > "$HERE/crates/pipe71-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/pipe/gen_shell.py" --lanes "${PIPE_LANES:-1}" --width "${PIPE_WIDTH:-8}" --pclk-mode "$MODE" --max-rate "$MAXR" "$OUT/pipe_phy.sv"
DEFS="+define+MAXR=$MAXR +define+WIDTH=${PIPE_WIDTH:-8} +define+LANES=${PIPE_LANES:-1} +define+SKPINT=${PIPE_SKPINT:-1180}"
[ "$MODE" = out ] && DEFS="$DEFS +define+PCLK_OUT"
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${PIPE_TARGET_ROOT:-/mnt/bulk/carc-target/pipe-e2e}/$(basename "$OUT")}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/pipe/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb $DEFS "$@" \
  "$OUT/pipe_phy.sv" "$HERE/rtl/pipe_ref/pipe_width_adapter.sv" "$HERE/rtl/pipe_ref/pipe_mac.sv" "$HERE/rtl/pipe_ref/pipe71_mon.sv" "$HERE/rtl/pipe_ref/tb.sv" \
  --rust-dep pcie-pipe-rev-carc="$HERE/crates/pcie-pipe-rev-carc" --rust-dep pipe71-carc="$HERE/crates/pipe71-carc"
