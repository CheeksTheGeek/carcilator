#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# enjoy-digital/litesata (BSD-2-Clause, Migen / LiteX SATA host core): clone at the pinned commit, read its build files (setup.py, test/Makefile, litesata/gen.py), create a venv
# outside the repository, run the project's OWN unit tests unmodified (Migen simulation of its link, command, identify, DMA, BIST and PHY control RTL: everything under test/ that
# does not need an FPGA board package or a newer LiteX), and cross-check its C reference models of the CRC and the scrambler (test/model/crc.c, scrambler.c, adapted from the
# Serial ATA specification) against the models of crates/sata on random vectors and on the full 65 535 Dword scrambler sequence. The design is unmodified.
# NOT done (stated in docs/ref/oss-litesata.md): LiteSATA's PHY boundary is a Xilinx / Lattice transceiver (GTX, GTH, GTY, ECP5 DCU), so its link and command layers cannot be put at the
# pins of the Carcilator testbench without writing a PHY shim; the generated core of `litesata_gen` instantiates the transceiver primitives.
# Usage: tools/oss/litesata.sh [out dir]      Prints `OSS litesata: PASS|FAIL`.
# Env: see common.sh; PYTHON_VERSION (default 3.12).
set -eu
. "$(dirname "$0")/common.sh"
PIN=238b95db5fad5a6542b44d18061588545dd40536
OUT=${1:-$OSS/out/litesata}
oss_clone litesata https://github.com/enjoy-digital/litesata "$PIN"
SRC=$OSS/litesata
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
VENV=$OSS/litesata-venv
if [ ! -x "$VENV/bin/python" ]; then
  uv venv "$VENV" --python "${PYTHON_VERSION:-3.12}" > "$OUT/venv.log" 2>&1
  uv pip install --python "$VENV/bin/python" migen litex pyyaml pytest liteiclink litex-boards >> "$OUT/venv.log" 2>&1
fi
fail=0
# 1. the project's own tests, unmodified
cd "$SRC"
set +e
"$VENV/bin/python" -m pytest test -q -p no:cacheprovider --ignore=test/test_bench.py --ignore=test/test_gen.py > "$OUT/pytest.log" 2>&1
rc=$?
set -e
tail -3 "$OUT/pytest.log"
if [ $rc -ne 0 ]; then fail=1; fi
[ "$(git -C "$SRC" status --porcelain | grep -v '^??' | wc -l)" = 0 ] || { echo "the clone was modified"; fail=1; }
# 2. its C models of the CRC and the scrambler against crates/sata
gcc -O2 -o "$OUT/crc" "$SRC/test/model/crc.c" 2> "$OUT/gcc.log"
gcc -O2 -o "$OUT/scrambler" "$SRC/test/model/scrambler.c" 2>> "$OUT/gcc.log"
(cd "$HERE" && taskset -c "$CPUS" cargo build -q --release -p sata --example oss_vectors)
VEC="$CARGO_TARGET_DIR/release/examples/oss_vectors"
[ -x "$VEC" ] || VEC=/mnt/bulk/carc-target/oss/release/examples/oss_vectors
python3 -I - "$OUT" <<'EOF'
import random, sys
random.seed(2026)
out = sys.argv[1]
for n in range(1, 41):
    words = [random.getrandbits(32) for _ in range(random.choice([1, 2, 5, 33, 129, 520]))]
    open(f"{out}/vec{n}.txt", "w").write("\n".join(f"0x{w:08X}" for w in words) + "\n")
EOF
n=0
for f in "$OUT"/vec*.txt; do
  a=$("$OUT/crc" < "$f"); b=$("$VEC" crc < "$f")
  [ "$a" = "$b" ] || { echo "CRC differs on $f: LiteSATA $a, crates/sata $b"; fail=1; }
  n=$((n + 1))
done
echo "CRC vectors compared: $n"
"$OUT/scrambler" > "$OUT/scr_litesata.txt"; "$VEC" scr > "$OUT/scr_sata.txt"
if cmp -s "$OUT/scr_litesata.txt" "$OUT/scr_sata.txt"; then echo "scrambler: $(wc -l < "$OUT/scr_sata.txt") Dwords identical"; else echo "scrambler sequences differ"; fail=1; fi
if [ $fail -eq 0 ]; then echo "OSS litesata: PASS"; else echo "OSS litesata: FAIL"; exit 1; fi
