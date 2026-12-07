#!/bin/bash
# Generate a standalone LiteDRAM DDR4 core (Verilog) into the scratch tree. Nothing generated is committed.
# usage: tools/litedram/gen.sh <config.yml> <outdir> [litedram_gen extra args]
# env:   POR_CYCLES  power-on-reset count patched into the core (default 64; LiteDRAM's own value is
#                    input_clk_freq*100e-3 = 100 ms of input clock, far too long to simulate).
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
S=/mnt/bulk/carc-scratch-models/litedram
CFG=$(readlink -f "$1"); OUT=$2; shift 2
export TMPDIR=/mnt/ssd/carc-ia/x1/tmp
mkdir -p "$OUT" "$TMPDIR"
cd "$OUT"
taskset -c 1-2 timeout 900 "$S/venv/bin/litedram_gen" "$CFG" --name litedram_core --output-dir "$OUT/build" "$@"
V="$OUT/build/gateware/litedram_core.v"
# Documented post-generation patch: shorten the 100 ms POR (gates BUFGCE/BUFGCE_DIV, i.e. sys_clk).
n=$(grep -c "main_por_count = 32'd[0-9]*;" "$V")
[ "$n" = 1 ] || { echo "por_count reset constant not found exactly once ($n)"; exit 1; }
sed -i "s/main_por_count = 32'd[0-9]*;/main_por_count = 32'd${POR_CYCLES:-64};/" "$V"
echo "patched POR to ${POR_CYCLES:-64} input-clock cycles"
# Documented post-generation patch 2 (F6): shadow the outputs of every `always @(*)` so a refresher/multiplexer
# handshake cannot ping-pong through intra-process glitches (zero-delay loop at the first refresh).
python3 -I "$HERE/fix_comb_glitch.py" "$V"
