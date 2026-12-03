#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# LiteDRAM (enjoy-digital/litedram, pinned in tools/oss/litedram_env.sh) with its LPDDR4SimPHY, generated into scratch by tools/oss/gen/litedram_simphy.py,
# against our LPDDR4 die model (crates/lpddr4-carc, 4 Gb x16 one channel, clock 625 MHz): generate, patch the generated Verilog for event-driven simulators
# (tools/litedram/fix_comb_glitch.py: the LiteX `always @(*)` glitch of docs/ref/litedram-ddr4.md F6 / F8), build under Carcilator with
# tools/oss/rtl/tb_ld_lpddr4.sv, run: DFII init sequence over the CSR bus, read bitslip scan, random masked writes and read-back.
# Nothing generated is committed. Results: docs/ref/oss-ld-lpddr4.md.
# Gate (three runs of one build):
#   A  LPDDR4SimPHY as generated: the first write violates exactly the documented rules (tDQSS, tWPRE, WR(strobe), X(write data)): the simulation PHY drives
#      free-running strobe toggles in the sys cycles before and after the data cycle (docs/ref/oss-ld-lpddr4.md); no other rule may be reported;
#   B  +DQSGATE (the pad-level DQS enable of a real PHY, in the bench; LiteDRAM unchanged): read bitslip scan, 200 masked / full writes at addresses spread over
#      rows and banks, read back and compared: PASS, `LPDDR4 VIOLATIONS: 0`;
#   C  B with +FLIP_WR=8 (one DQ bit inverted in one write burst): the data compare must FAIL, 0 model violations.
# Usage: tools/oss/ld_lpddr4.sh [out dir]      Prints `OSS ld-lpddr4: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 3000).
set -eu
. "$(dirname "$0")/common.sh"
. "$HERE/tools/oss/litedram_env.sh"
OUT=${1:-$OSS/out/ld_lpddr4}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
rm -rf "$OUT/core"
taskset -c "$CPUS" timeout 900 "$LD_PY" -I "$HERE/tools/oss/gen/litedram_simphy.py" --phy lpddr4 --sys-mhz 78.125 --out "$OUT/core" > "$OUT/gen.log" 2>&1 \
  || { tail -20 "$OUT/gen.log"; echo "OSS ld-lpddr4: FAIL (generator)"; exit 1; }
V=$OUT/core/gateware/litedram_core.v
python3 -I "$HERE/tools/litedram/fix_comb_glitch.py" "$V" > "$OUT/patch.log" 2>&1
oss_shell_crates lpddr4-carc
python3 -I "$HERE/tools/lpddr4/gen_shell.py" 4 1600 --channels 1 --tck 1600 --name lpddr4_die -o "$OUT/shell.sv"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-ld-lpddr4}
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb -Wno-fatal \
  "$OUT/shell.sv" "$V" "$HERE/tools/oss/rtl/tb_ld_lpddr4.sv" --rust-dep lpddr4-carc="$HERE/crates/lpddr4-carc" > build.log 2>&1 \
  || { tail -40 build.log; echo "OSS ld-lpddr4: FAIL (build)"; exit 1; }
set +e
runv() {   # runv <log> <plusargs...>
  local log=$1; shift
  timeout "${RUN_TIMEOUT:-3000}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb +LPDDR4_PRINT_PER_RULE=3 "$@" > "$log" 2>&1
}
runv runA.log
runv run.log +DQSGATE ${LD_RUN_ARGS:-}; rcB=$?
runv runC.log +DQSGATE +FLIP_WR=8
set -e
rules() { grep -h "^LPDDR4 RULE-COUNT" "$1" | sed -E 's/.*\] ([^:]+): ([0-9]+)/\1=\2/' | sort | tr '\n' ' '; }
echo "A (SimPHY as generated): $(rules runA.log)"
grep -E "^LD-LPDDR4: (read bitslip|FAIL|PASS)|LPDDR4 VIOLATIONS" run.log | head -6
fail=0
[ "$(rules runA.log | sed -E 's/=[0-9]+//g')" = "WR(strobe) X(write data) tDQSS tWPRE " ] || { echo "A: rule set differs from the documented one"; fail=1; }
[ $rcB -eq 0 ] && grep -q "^LD-LPDDR4: PASS" run.log && grep -q "^LPDDR4 VIOLATIONS: 0" run.log || { echo "B: not PASS / violations"; fail=1; }
grep -q "^LD-LPDDR4: FAIL word" runC.log && grep -q "^LPDDR4 VIOLATIONS: 0" runC.log && ! grep -q "^LD-LPDDR4: PASS" runC.log || { echo "C: the flipped write was not caught"; fail=1; }
[ $fail -eq 0 ] && echo "OSS ld-lpddr4: PASS" || { echo "OSS ld-lpddr4: FAIL"; exit 1; }
