#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Extract the licensed JESD406-5D PDF to text outside the repository (never committed) and strip the per-page download watermark.
# Usage: tools/spd/extract.sh [pdf]     Output: /mnt/ssd/carc-models-specs/spd/{jesd406-5d.txt,clean.txt}
set -eu
PDF=${1:-/root/hw-specs/jedec/lpddr/JESD406-5D.pdf}
OUT=/mnt/ssd/carc-models-specs/spd
mkdir -p "$OUT"
pdftotext -layout "$PDF" "$OUT/jesd406-5d.txt"
# the watermark prints as lines of one or two letters; blank lines and the download banner go too
grep -v -E '^\s*(o|lo|er|at|W|of|ity|rs|ve|ni|U|e|Th)?\s*$|^Downloaded by' "$OUT/jesd406-5d.txt" > "$OUT/clean.txt"
wc -l "$OUT/clean.txt"
