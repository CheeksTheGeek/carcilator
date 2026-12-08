#!/bin/bash
# Build the block-mode PIPE end-to-end testbench with Carcilator: the shell for 1 lane / 32 bits / 8.0 .. 32.0 GT/s with the 128b/130b ports connected
# (gen_shell.py --blocks), the SystemVerilog block-mode MAC rtl/pipe_ref/pipe_blkmac.sv and the testbench rtl/pipe_ref/tb_blk.sv, with
# crates/pcie-pipe-carc as the foreign module (the spec-mode training node is the partner with +PIPE_SPEC=1).
# Usage: tools/pipe/build_blk.sh <out dir>        Run: <out dir>/obj/Vtb +PIPE_SPEC=1 [+BLK_FAULT=<n>]
# Env: BLK_MAXR = highest rate the MAC trains to (1 = 5.0 GT/s: 8b/10b, no equalization; 2 = 8.0 GT/s default, 3 = 16.0, 4 = 32.0 GT/s; the PHY PCLK is 500 MHz up to 16.0 GT/s and
#      1000 MHz at 32.0 GT/s: Table 3-1 on the 32-bit path); BLK_PCLK overrides the PCLK in MHz (500 or 1000).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT=$1; shift
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-2-3}
MAXR=${BLK_MAXR:-2}
case "$MAXR" in 1|2|3) PCLK=500 ;; 4) PCLK=1000 ;; *) echo "BLK_MAXR=$MAXR: want 1, 2, 3 or 4"; exit 2 ;; esac
PCLK=${BLK_PCLK:-$PCLK}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie-pipe-carc/Cargo.toml.in" > "$HERE/crates/pcie-pipe-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie-pipe-rev-carc/Cargo.toml.in" > "$HERE/crates/pcie-pipe-rev-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/pipe/gen_shell.py" --lanes 1 --width 32 --pclk-mode out --pclk-mhz "$PCLK" --max-rate "$MAXR" --blocks "$OUT/pipe_phy.sv"
sed "s/parameter MAXR = 2;/parameter MAXR = $MAXR;/; s/parameter PCLKM = 500;/parameter PCLKM = $PCLK;/" "$HERE/rtl/pipe_ref/tb_blk.sv" > "$OUT/tb_blk.sv"
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${PIPE_TARGET_ROOT:-/mnt/bulk/carc-target/pcis2-blk}/$(basename "$OUT")}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/pcis2/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb "$@" \
  "$OUT/pipe_phy.sv" "$HERE/rtl/pipe_ref/pipe_blkmac.sv" "$OUT/tb_blk.sv" \
  --rust-dep pcie-pipe-rev-carc="$HERE/crates/pcie-pipe-rev-carc"
