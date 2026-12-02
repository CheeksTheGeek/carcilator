#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# ultraembedded/core_ddr3_controller (src_v/ddr3_axi.v + ddr3_axi_pmem.v + ddr3_axi_retime.v + ddr3_core.v + ddr3_dfi_seq.v: an AXI-4 DDR3 controller with a
# DFI interface, DLL-off mode at 100 MHz) against our DDR3 component model (crates/ddr3-carc, x16 2 Gb, DLL-off clock): clone at the pinned commit,
# build under Carcilator with tools/oss/rtl/oss_ddr3_phy.sv (the behavioural stand-in of the design's Xilinx 7-series PHY, written from that PHY's source)
# and tools/oss/rtl/tb_ue_ddr3.sv (AXI-4 master with a shadow memory). The design is unmodified; src_v/phy/ (Xilinx / Lattice primitives), tb/ (a vendor
# DDR3 simulation model) and examples/ are not used. Results: docs/ref/oss-ue-ddr3.md.
# Gate: the clean run must PASS (every written byte read back equal, 0 model violations, the design's own SIMULATION assertions on) and the run with
# +PHY_FLIP_WR=3 (one DQ bit flipped on the third write) must FAIL the bench's data compare (the check can fail), and a run with a 26 ms idle tail must report exactly
# the design's refresh-interval finding (tREFI(postpone), first after 20 ms).
# Usage: tools/oss/ue_ddr3.sh [out dir]      Prints `OSS ue-ddr3: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 3000), UE_DEFS (extra carcilator args, e.g. -GNOPS=100).
set -eu
. "$(dirname "$0")/common.sh"
PIN=a03492a6000ca0185c615060b171bda64806a7bb
OUT=${1:-$OSS/out/ue_ddr3}
oss_clone ddr3c https://github.com/ultraembedded/core_ddr3_controller "$PIN"
RTL=$OSS/ddr3c/src_v
oss_shell_crates ddr3-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/ddr3/gen_shell.py" 16 2048 DDR3-800E --tck 10000 --name ddr3_comp --dll-off-clock -o "$OUT/shell.sv"
# the design has a module called ddr3_core as well: rename the foreign device core of the shell
sed -i 's/\bddr3_core\b/ddr3_dev_core/g' "$OUT/shell.sv"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-ue-ddr3}
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} -DSIMULATION ${UE_DEFS:-} -Mdir obj --top-module tb -Wno-fatal \
  "$OUT/shell.sv" "$RTL"/ddr3_axi.v "$RTL"/ddr3_axi_pmem.v "$RTL"/ddr3_axi_retime.v "$RTL"/ddr3_core.v "$RTL"/ddr3_dfi_seq.v \
  "$HERE/tools/oss/rtl/oss_ddr3_phy.sv" "$HERE/tools/oss/rtl/tb_ue_ddr3.sv" --rust-dep ddr3-carc="$HERE/crates/ddr3-carc" > build.log 2>&1 \
  || { tail -40 build.log; echo "OSS ue-ddr3: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-3000}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb > run.log 2>&1
rc=$?
set -e
grep -E "^UE-DDR3|^OSS-PHY|^DDR3 VIOLATIONS" run.log | head -20
grep -h "DDR3 VIOLATION \[" run.log | sed -E 's/.*DDR3 VIOLATION \[[^]]*\] DDR3 ([^ ]+) .*/\1/' | sort | uniq -c | head -20
if [ $rc -ne 0 ] || ! grep -q "^UE-DDR3: PASS" run.log || ! grep -q "^DDR3 VIOLATIONS: 0" run.log; then
  echo "OSS ue-ddr3: FAIL (rc=$rc)"; exit 1
fi
# the bench's data check must be able to fail: a flipped DQ bit on one write is reported as a read-back mismatch
set +e
timeout "${RUN_TIMEOUT:-3000}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb +PHY_FLIP_WR=3 > flip.log 2>&1
set -e
grep -E "^UE-DDR3: FAIL" flip.log | head -3
if ! { grep -q "^UE-DDR3: FAIL page" flip.log && grep -q "^UE-DDR3: FAIL (" flip.log && ! grep -q "^UE-DDR3: PASS" flip.log; }; then
  echo "OSS ue-ddr3: FAIL (the flipped write was not caught)"; exit 1
fi
# design finding (docs/ref/oss-ue-ddr3.md): the controller's refresh period is 782 clocks = 7.82 us > tREFI 7.8 us, so refreshes fall behind by 20 ns each and the model's
# tREFI(postpone) rule (JESD79-3F 4.15: at most 8 postponed) first fires after ~22.5 ms. A run with an idle tail past that must report exactly that rule, and the data still compare.
set +e
timeout "${RUN_TIMEOUT:-3000}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb +IDLE_US=26000 > idle.log 2>&1
set -e
rules=$(grep -h "^DDR3 RULE-COUNT" idle.log | sed -E 's/.*\] ([^:]+): ([0-9]+)/\1=\2/' | tr '\n' ' ')
first=$(grep -m1 "DDR3 VIOLATION \[" idle.log | sed -E 's/.* violated at ([0-9]+) ps.*/\1/')
echo "idle tail 26 ms: rules: $rules first at ${first:-none} ps"
if grep -q "^UE-DDR3: PASS" idle.log && [ "$(echo "$rules" | sed -E 's/=[0-9]+//g')" = "tREFI_postpone " ] && [ "${first:-0}" -gt 20000000000 ]; then
  echo "OSS ue-ddr3: PASS"
else
  echo "OSS ue-ddr3: FAIL (the refresh-interval finding is not reproduced exactly)"; exit 1
fi
