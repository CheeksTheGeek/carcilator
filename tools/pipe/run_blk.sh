#!/bin/bash
# The block-mode SystemVerilog MAC (rtl/pipe_ref/pipe_blkmac.sv) under Carcilator against the Rust spec-mode partner: the positive run (reset, detect,
# power-up, Polling / Configuration / L0 at 2.5 GT/s, speed change to 8.0 GT/s, Recovery.Equalization phases 1..3, Recovery.Idle, L0 in 128b/130b
# blocks, every checker silent) and one negative run per new rule: the MAC commits one defect (+BLK_FAULT=n) and the run counts only if the rule's
# own id is reported (never a timeout).
# Usage: tools/pipe/run_blk.sh [out root]     (default /mnt/bulk/carc-scratch-models/pipe/blk)
# Env: CPUS (default 2-3), CARC, CARC_SRC, TMPDIR as in build_blk.sh; RUN_TIMEOUT (per run, default 600 s); SKIP_BUILD=1 reuses <root>/build.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
ROOT=${1:-/mnt/bulk/carc-scratch-models/pipe/blk}
CPUS=${CPUS:-2-3}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
mkdir -p "$ROOT"
fail=0
if [ -z "${SKIP_BUILD:-}" ]; then
  CPUS=$CPUS "$HERE/tools/pipe/build_blk.sh" "$ROOT/build" > "$ROOT/build.log" 2>&1 || { echo "FAIL  build (see $ROOT/build.log)"; exit 1; }
fi
V="$ROOT/build/obj/Vtb"
log="$ROOT/positive.log"
taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$V" +PIPE_SPEC=1 > "$log" 2>&1
if grep -q "^BLK E2E PASS" "$log" && ! grep -q "PIPE VIOLATION" "$log"; then
  echo "PASS  positive: $(grep -m1 '^BLK E2E PASS' "$log")"
else
  echo "FAIL  positive: $(grep -m1 'BLK E2E' "$log")"; fail=$((fail + 1))
fi
# fault number -> the rule id that must appear
for pair in "1 PHY-EQ-01" "2 PHY-TS-03" "3 PHY-TS-04" "4 PHY-TS-05" "5 PHY-EI-01" "6 PIPE-BLK-02a" "7 PIPE-BLK-01"; do
  set -- $pair
  n=$1; id=$2
  log="$ROOT/fault$n.log"
  taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$V" +PIPE_SPEC=1 +BLK_FAULT="$n" > "$log" 2>&1
  if grep -q "PIPE VIOLATION.* $id\b\|PIPE VIOLATION: $id" "$log" && ! grep -q "E2E TIMEOUT" "$log"; then
    echo "PASS  fault $n -> $id: $(grep -m1 "$id" "$log" | cut -c1-120)"
  else
    echo "FAIL  fault $n -> $id (not reported): $(grep -m1 'PIPE VIOLATION\|E2E' "$log" | cut -c1-120)"; fail=$((fail + 1))
  fi
done
[ "$fail" = 0 ] && echo "ALL PASS" || echo "$fail FAILURE(S)"
exit "$fail"
