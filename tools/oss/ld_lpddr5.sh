#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# LiteDRAM (enjoy-digital/litedram, pinned in tools/oss/litedram_env.sh) with its LPDDR5SimPHY (1:1, WCK:CK 2:1, sys 100 MHz), generated into scratch by
# tools/oss/gen/litedram_simphy.py --phy lpddr5, against our LPDDR5 die model (crates/lpddr5-carc, 8 Gb x16 one channel): generate, patch the generated Verilog for event-driven
# simulators (tools/litedram/fix_comb_glitch.py), translate the generated init_sequence() into a bench include (tools/oss/gen/init_seq_sv.py), build under Carcilator with
# tools/oss/rtl/tb_ld_lpddr5.sv, run: the BIOS' MRW sequence over the CSR bus, read bitslip scan, random full / masked writes and read-back.
# Gate (three runs of one build): A the SimPHY as generated: exactly X_data + ZQ_seq (write data one UI late, ZQ latch without start); B +CMDSHIFT=2500 (command / CK / WCK path of the
# die one UI later, the board-level correction of that offset) +RDDLY=625: data PASS, exactly the ZQ_seq finding; C = B with +FLIP_WR=8: the data compare must FAIL.
# Nothing generated is committed. Results: docs/ref/oss-ld-lpddr5.md.
# Usage: tools/oss/ld_lpddr5.sh [out dir]      Prints `OSS ld-lpddr5: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 3000), LD_RUN_ARGS (extra plusargs of the main run).
set -eu
. "$(dirname "$0")/common.sh"
. "$HERE/tools/oss/litedram_env.sh"
OUT=${1:-$OSS/out/ld_lpddr5}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
rm -rf "$OUT/core"
taskset -c "$CPUS" timeout 900 "$LD_PY" -I "$HERE/tools/oss/gen/litedram_simphy.py" --phy lpddr5 --sys-mhz 100 --out "$OUT/core" > "$OUT/gen.log" 2>&1 \
  || { tail -20 "$OUT/gen.log"; echo "OSS ld-lpddr5: FAIL (generator)"; exit 1; }
V=$OUT/core/gateware/litedram_core.v
python3 -I "$HERE/tools/litedram/fix_comb_glitch.py" "$V" > "$OUT/patch.log" 2>&1
oss_shell_crates lpddr5-carc
python3 -I "$HERE/tools/lpddr5/gen_shell.py" 16 8 L5 6400 --tck 10000 --name lpddr5_die -o "$OUT/shell.sv"
python3 -I "$HERE/tools/oss/gen/init_seq_sv.py" "$OUT/core/software/include/generated/sdram_phy.h" "$OUT/core/csr.csv" "$OUT/init_seq.svh"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-ld-lpddr5}
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} -I"$OUT" -Mdir obj --top-module tb -Wno-fatal \
  "$OUT/shell.sv" "$V" "$HERE/tools/oss/rtl/tb_ld_lpddr5.sv" --rust-dep lpddr5-carc="$HERE/crates/lpddr5-carc" > build.log 2>&1 \
  || { tail -40 build.log; echo "OSS ld-lpddr5: FAIL (build)"; exit 1; }
set +e
runv() {   # runv <log> <plusargs...>
  local log=$1; shift
  timeout "${RUN_TIMEOUT:-3000}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb +LPDDR5_PRINT_PER_RULE=3 "$@" > "$log" 2>&1
}
runv runA.log
runv run.log +CMDSHIFT=2500 +RDDLY=625 ${LD_RUN_ARGS:-}
runv runC.log +CMDSHIFT=2500 +RDDLY=625 +FLIP_WR=8
set -e
rules() { grep -h "^LPDDR5 RULE-COUNT" "$1" | sed -E 's/.*\] ([^:]+): ([0-9]+)/\1=\2/' | sort | tr '\n' ' '; }
echo "A (SimPHY as generated): $(rules runA.log)"
grep -E "^LD-LPDDR5: (read bitslip|FAIL|PASS)|LPDDR5 VIOLATIONS" run.log | head -6
echo "B rules: $(rules run.log)"
fail=0
[ "$(rules runA.log | sed -E 's/=[0-9]+//g')" = "X_data ZQ_seq " ] && grep -q "^LD-LPDDR5: FAIL" runA.log || { echo "A: rule set / outcome differs from the documented one"; fail=1; }
grep -q "^LD-LPDDR5: PASS" run.log && [ "$(rules run.log)" = "ZQ_seq=1 " ] || { echo "B: not PASS with exactly the documented ZQ_seq finding"; fail=1; }
grep -q "^LD-LPDDR5: FAIL word" runC.log && [ "$(rules runC.log)" = "ZQ_seq=1 " ] && ! grep -q "^LD-LPDDR5: PASS" runC.log || { echo "C: the flipped write was not caught"; fail=1; }
[ $fail -eq 0 ] && echo "OSS ld-lpddr5: PASS" || { echo "OSS ld-lpddr5: FAIL"; exit 1; }
