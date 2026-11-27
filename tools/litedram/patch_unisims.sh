#!/bin/bash
# Work around Carcilator front-end gaps on Xilinx unisims, on SCRATCH COPIES only (never in the repo):
#   F1  `(PIN !== 1'bz)` / `(PIN === 1'bz)` z-tests on instance inputs -> "tristate in top-level IO"
#       replaced by the constants they evaluate to for any driven pin (1'b1 / 1'b0).
#   F2  `assign (weak1, strong0) glbl.PLL_LOCKG = ...` hierarchical strength driver of a tri net (MMCME4_ADV);
#       PLL_LOCKG feeds nothing but glbl, so the line is dropped.
#   F3  `specify ... endspecify` blocks (pin-to-pin path delays and, under XIL_TIMING, timing checks): Carcilator's
#       native codegen turns each into code per instance; stripping them shrinks the generated Rust 5x
#       (16 x OSERDESE3: 4.8 MB -> 0.95 MB). Cost: the nominal 100 ps CLK=>OQ style path delays are lost.
# usage: patch_unisims.sh <src_unisim_dir> <dst_dir>
set -euo pipefail
src=$1; dst=$2
mkdir -p "$dst"
for f in "$src"/*.v; do
  b=$(basename "$f")
  sed -E \
    -e "s/\(([A-Za-z_][A-Za-z_0-9]*(\[[0-9]+\])?) *!== *1'bz\)/1'b1/g" \
    -e "s/\(([A-Za-z_][A-Za-z_0-9]*(\[[0-9]+\])?) *=== *1'bz\)/1'b0/g" \
    -e "/assign *\(weak1, *strong0\) *glbl\.PLL_LOCKG/d" \
    -e "/^[[:space:]]*specify[[:space:]]*\$/,/^[[:space:]]*endspecify/d" \
    "$f" > "$dst/$b"
done
echo "patched $(ls "$dst" | wc -l) files into $dst"
