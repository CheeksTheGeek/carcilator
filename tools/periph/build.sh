#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one periph end-to-end testbench with Carcilator: generate the foreign-module declarations (gen_shell.py), compile them with
# the reference RTL (rtl/periph_ref) and crates/periph-carc as the foreign-module crate.
# Usage: tools/periph/build.sh <i2c|spi|uart|u16550|jtag|sd> <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 1-2 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: PERIPH_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target), CARC (carcilator binary),
#      CARC_SRC (Carcilator source tree the binary was built from: its crates/carcilator-rt is the runtime the generated model links,
#      and periph-carc must name the same one), CPUS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
PROTO=$1; NAME=$2; OUT=$3; shift 3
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
CPUS=${CPUS:-1-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/periph-carc/Cargo.toml.in" > "$HERE/crates/periph-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/periph/gen_shell.py" --out "$OUT/shell.sv"
RTL="$HERE/rtl/periph_ref"
case "$PROTO" in
  i2c)  FILES="$RTL/i2c_target_regs.sv $RTL/i2c_ctrl_eeprom.sv"; TB="$RTL/tb_i2c.sv" ;;
  spi)  FILES="$RTL/spi_target.sv"; TB="$RTL/tb_spi.sv" ;;
  uart) FILES="$RTL/uart_loop_fifo.sv"; TB="$RTL/tb_uart.sv" ;;
  u16550) FILES="$RTL/uart16550.sv"; TB="$RTL/tb_u16550.sv" ;;
  jtag) FILES="$RTL/jtag_tap.sv"; TB="$RTL/tb_jtag.sv" ;;
  sd)   FILES="$RTL/sd_host_ref.sv"; TB="$RTL/tb_sd.sv" ;;
  *) echo "protocol must be i2c|spi|uart|u16550|jtag|sd"; exit 1 ;;
esac
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${PERIPH_TARGET_ROOT:-/mnt/bulk/carc-target}/${PERIPH_TARGET_PFX:-periph-}$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/periph/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" $FILES "$TB" \
  --rust-dep periph-carc="$HERE/crates/periph-carc"
