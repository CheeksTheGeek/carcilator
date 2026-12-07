#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# enjoy-digital/litepcie, UltraScale+ standalone core (USPPCIEPHY -> pcie4_uscale_plus, Gen3 x4, 128-bit, MSI, 1 DMA channel with
# loopback, MMAP window): clone at the pinned commit, generate the core with litepcie's own generator (litepcie.gen, python venv
# under $OSS/venv made with uv), generate the pcie4 shell for its `pcie_usp` instance, build under Carcilator and run the host
# program `litepcie_usp` (crates/pcie4-carc/src/oss_litepcie.rs). Results: docs/ref/oss-litepcie.md.
# Usage: tools/oss/litepcie.sh [out dir]      Prints `OSS litepcie: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 900), LIMIT_NS (simulated time, default 600000).
set -eu
. "$(dirname "$0")/common.sh"
PIN=2d7377ad52eac5a0f17871f23d98e08a7cad3faf
# litex / migen pins as tools/litedram/setup.sh (the LitePCIe generator needs litex)
MIGEN=e19524c963a8342952840983047557707fbe0b6a
LITEX=cb7527b6a2e731e6e126d34756ba2c1d9fb86f0a
OUT=${1:-$OSS/out/litepcie}
oss_clone litepcie https://github.com/enjoy-digital/litepcie "$PIN"
if [ ! -x "$OSS/venv/bin/python" ]; then
  uv venv --python 3.12 "$OSS/venv"
  UV_LINK_MODE=copy uv pip install --python "$OSS/venv/bin/python" "migen @ git+https://github.com/m-labs/migen@$MIGEN" \
    "litex @ git+https://github.com/enjoy-digital/litex@$LITEX" pyyaml
fi
oss_shell_crates pcie4-carc
mkdir -p "$OUT/gen/hdr" "$OUT/sim"
OUT=$(cd "$OUT" && pwd)
(cd "$OUT/gen" && "$OSS/venv/bin/python" -I -c "
import sys; sys.path.insert(0, '$OSS/litepcie'); sys.argv = ['litepcie_gen', '$HERE/tools/oss/cfg/litepcie_usp.yml', '--output-dir', 'build', '--header-dir', 'hdr']
from litepcie.gen import main; main()" > gen.log 2>&1) || { tail -20 "$OUT/gen/gen.log"; echo "OSS litepcie: FAIL (generate)"; exit 1; }
python3 -I "$HERE/tools/pcie4/gen_shell.py" "$HERE/tools/oss/cfg/litepcie_usp.json" "$OUT/sim/shell.sv"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-litepcie}
cd "$OUT/sim"
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile --legacy-star-init ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb -DOSS_LIMIT_NS=${LIMIT_NS:-600000} \
  -Wno-fatal shell.sv "$HERE/tools/oss/rtl/ibufds_gte4.v" "$HERE/tools/oss/rtl/fdpe.v" "$OUT/gen/build/gateware/litepcie_core.v" \
  "$HERE/tools/oss/rtl/tb_litepcie.sv" --rust-dep pcie4-carc="$HERE/crates/pcie4-carc" > build.log 2>&1 || { tail -40 build.log; echo "OSS litepcie: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-900}" taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=litepcie_usp +PCIE4_CHECK > run.log 2>&1
rc=$?
set -e
grep -E "PCIE4:|CHK-TL|Error|error" run.log | tail -40
if [ $rc -eq 0 ] && grep -q "^PCIE4: PASS" run.log && ! grep -q "PCIE4: FAIL\|CHK-TL: .*FAIL" run.log; then
  echo "OSS litepcie: PASS"
else
  echo "OSS litepcie: FAIL (rc=$rc)"; exit 1
fi
