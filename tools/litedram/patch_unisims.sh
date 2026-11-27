#!/bin/bash
# Work around Carcilator front-end gaps on Xilinx unisims, on SCRATCH COPIES only (never in the repo):
#   F1  `(PIN !== 1'bz)` / `(PIN === 1'bz)` z-tests on instance inputs -> "tristate in top-level IO"
#       rewritten without a z literal: !== z  ->  (X === 0 || X === 1 || X === x), === z -> its negation. (A first
#       version replaced them by constants; that is WRONG for unconnected inputs, which the unisims rely on reading
#       as z -- e.g. MMCME4_ADV's unconnected DCLK/DEN/DI became x and LOCKED never rose.)
#   F2  `assign (weak1, strong0) glbl.PLL_LOCKG = ...` hierarchical strength driver of a tri net (MMCME4_ADV);
#       PLL_LOCKG feeds nothing but glbl, so the line is dropped.
#   F3  `specify ... endspecify` blocks (pin-to-pin path delays and, under XIL_TIMING, timing checks): Carcilator's
#       native codegen turns each into code per instance; stripping them shrinks the generated Rust 5x
#       (16 x OSERDESE3: 4.8 MB -> 0.95 MB). Cost: the nominal 100 ps CLK=>OQ style path delays are lost.
#   F5  startup race in BUFGCE_DIV.v: two `always @(trig_attr) begin #1; ...` blocks, the second reads what the first
#       writes (BUFGCE_DIVIDE_BIN). iverilog runs them in source order, Carcilator and Verilator do not, so the
#       first/second toggle counts stayed 1 and sys_clk came out undivided. The reader's delay is changed to #2.
# usage: patch_unisims.sh <src_unisim_dir> <dst_dir>
set -euo pipefail
src=$1; dst=$2
mkdir -p "$dst"
for f in "$src"/*.v; do
  b=$(basename "$f")
  sed -E \
    -e "s/\\(([A-Za-z_][A-Za-z_0-9]*(\\[[0-9]+\\])?) *!== *1'bz\\)/(\\1 === 1'b0 || \\1 === 1'b1 || \\1 === 1'bx)/g" \
    -e "s/\\(([A-Za-z_][A-Za-z_0-9]*(\\[[0-9]+\\])?) *=== *1'bz\\)/(!(\\1 === 1'b0 || \\1 === 1'b1 || \\1 === 1'bx))/g" \
    -e "/assign *\(weak1, *strong0\) *glbl\.PLL_LOCKG/d" \
    -e "/^[[:space:]]*specify[[:space:]]*\$/,/^[[:space:]]*endspecify/d" \
    "$f" > "$dst/$b"
done
perl -0pi -e 's/(always @ \(trig_attr\) begin\s+)#1;(\s+case \(BUFGCE_DIVIDE_BIN\))/$1#2;$2/' "$dst/BUFGCE_DIV.v"
grep -q "#2;" "$dst/BUFGCE_DIV.v" || { echo "F5 patch did not apply"; exit 1; }
echo "patched $(ls "$dst" | wc -l) files into $dst"
