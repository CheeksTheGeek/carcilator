#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The PIPE environment checked against the Base Specification revision of each era (`+PIPE_SPEC_REV=`, docs/ref/pcie-versions.md):
#  * one clean run per Gen rate at its era's revision: Gen1 (2.5 GT/s) @1.0, Gen2 (5.0) @2.0, Gen3 (8.0) @3.0, Gen4 (16.0) @4.0, Gen5 (32.0) @5.0;
#  * one fault run per revision whose rule ID the checker reports at that revision and does not report at the revision before it (the rule did not
#    exist there, or its limit was another): 1.0 PIPE-RATE-02 (a Gen2 build: Rate 5.0 GT/s is not defined by 1.0; 2.0 and later accept it),
#    2.0 PIPE-DET-04 (Detect.Quiet of 30 ms: Base 1.0 allows 64 ms, 2.0 and later 12 ms), 3.0 PHY-EQ-01 (an Equalization Control step skipped:
#    Recovery.Equalization is from 3.0), 4.0 PHY-SKP-05 (a bad Control SKP OS: from 4.0), 5.0 PHY-TS-04 (Transmitter Precoding On below 32 GT/s: 5.0).
#    2.0 PIPE-POL-01 (Polling.Active of 30 ms, +PIPE_MAC_FAULT=31: Base 1.0 has no Polling.Active timeout, 2.0 and later 24 ms),
#    Each fault is also run at the revision before, with +PIPE_STOP_ON_VIOLATION=0 so that it runs to the end, and its rule ID must be absent.
#    Base 6.0: no rule that exists only from 6.0 (Flit, 1b/1b, L0p) is reachable in this environment (no 64 GT/s PHY): the 6.0 fault runs (Flit CRC,
#    Flit sequence number) are in tools/pcie-rev/run_flit_rev.sh, on the pcieVhost back-to-back Flit scenarios; the clean run at 6.0 is the default
#    of the other scripts.
# Usage: tools/pipe/run_spec_rev.sh <out root>     Env: CPUS (default 1-15,17-31), RUN_TIMEOUT (per run, default 900 s), SKIP_BUILD=1.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
ROOT=${1:?usage: run_spec_rev.sh <out root>}
CPUS=${CPUS:-1-15,17-31}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
mkdir -p "$ROOT"
rm -f "$ROOT/.ran"
fail=0
if [ -z "${SKIP_BUILD:-}" ]; then
  for g in 1 2; do
    CPUS=$CPUS "$HERE/tools/pipe/build.sh" "$ROOT/g$g" $((g - 1)) in > "$ROOT/g$g.build.log" 2>&1 || { echo "FAIL  build g$g (see $ROOT/g$g.build.log)"; exit 1; }
  done
  for R in 2 3 4; do
    BLK_MAXR=$R CPUS=$CPUS "$HERE/tools/pipe/build_blk.sh" "$ROOT/r$R" > "$ROOT/r$R.build.log" 2>&1 || { echo "FAIL  build r$R (see $ROOT/r$R.build.log)"; exit 1; }
  done
fi
# run <log> <dir> <args...>
run() {
  local log=$1 dir=$2; shift 2
  echo "$log" >> "$ROOT/.ran"
  (cd "$dir" && taskset -c "$CPUS" timeout "$RUN_TIMEOUT" ./obj/Vtb "$@" > "$log" 2>&1)
}
clean() { # name dir rev args...: the run passes with no violation
  local name=$1 dir=$2 rev=$3; shift 3
  local log="$ROOT/$name.log"
  run "$log" "$dir" +PIPE_SPEC_REV="$rev" "$@"
  if grep -qE "^(PIPE|BLK) E2E PASS" "$log" && ! grep -q "PIPE VIOLATION" "$log"; then echo "PASS  $name @ $rev: $(grep -m1 -E '^(PIPE|BLK) E2E PASS' "$log" | cut -c1-110)"
  else echo "FAIL  $name @ $rev: $(grep -m1 -E 'E2E|VIOLATION' "$log" | cut -c1-140)"; fail=$((fail + 1)); fi
}
fault() { # name dir rev rule args...: the rule ID is reported at rev (and the run is not a timeout)
  local name=$1 dir=$2 rev=$3 rule=$4; shift 4
  local log="$ROOT/$name.log"
  run "$log" "$dir" +PIPE_SPEC_REV="$rev" "$@"
  if grep -q "PIPE VIOLATION.*$rule" "$log" && ! grep -q "E2E TIMEOUT" "$log"; then echo "PASS  $name @ $rev: $rule reported: $(grep -m1 "$rule" "$log" | cut -c1-120)"
  else echo "FAIL  $name @ $rev: $rule not reported: $(grep -m1 -E 'E2E|VIOLATION' "$log" | cut -c1-140)"; fail=$((fail + 1)); fi
}
absent() { # name dir rev rule args...: the rule ID is not reported at rev (other rules may be: the run goes on to the end)
  local name=$1 dir=$2 rev=$3 rule=$4; shift 4
  local log="$ROOT/$name.log"
  run "$log" "$dir" +PIPE_SPEC_REV="$rev" +PIPE_STOP_ON_VIOLATION=0 "$@"
  if ! grep -q "PIPE VIOLATION.*$rule" "$log" && ! grep -q "E2E TIMEOUT" "$log" && grep -qE "E2E (PASS|FAIL)" "$log"; then echo "PASS  $name @ $rev: $rule absent ($(grep -c 'PIPE VIOLATION' "$log") other violation lines)"
  else echo "FAIL  $name @ $rev: $rule present or no verdict: $(grep -m1 -E 'E2E|VIOLATION' "$log" | cut -c1-140)"; fail=$((fail + 1)); fi
}
BLK="+PIPE_SPEC=1 +PIPE_MBEQ=1 +HOLD=0 +L0UNITS=40"
# ---- the clean runs, one per Gen rate at its era
clean gen1_at_1.0 "$ROOT/g1" 1.0
clean gen2_at_2.0 "$ROOT/g2" 2.0
clean gen3_at_3.0 "$ROOT/r2" 3.0 $BLK
clean gen4_at_4.0 "$ROOT/r3" 4.0 $BLK
clean gen5_at_5.0 "$ROOT/r4" 5.0 $BLK
# ---- the fault runs, one per revision
fault   f1_rate_02_at_1.0    "$ROOT/g2" 1.0 PIPE-RATE-02
absent  f1_rate_02_at_2.0    "$ROOT/g2" 2.0 PIPE-RATE-02
fault   f2_det_04_at_2.0     "$ROOT/g2" 2.0 PIPE-DET-04 +PIPE_MAC_FAULT=30
absent  f2_det_04_at_1.0     "$ROOT/g2" 1.0 PIPE-DET-04 +PIPE_MAC_FAULT=30
fault   f2_pol_01_at_2.0     "$ROOT/g2" 2.0 PIPE-POL-01 +PIPE_MAC_FAULT=31
absent  f2_pol_01_at_1.0     "$ROOT/g2" 1.0 PIPE-POL-01 +PIPE_MAC_FAULT=31
fault   f3_eq_01_at_3.0      "$ROOT/r2" 3.0 PHY-EQ-01 $BLK +BLK_FAULT=1
absent  f3_eq_01_at_2.0      "$ROOT/r2" 2.0 PHY-EQ-01 $BLK +BLK_FAULT=1
fault   f4_skp_05_at_4.0     "$ROOT/r3" 4.0 PHY-SKP-05 $BLK +BLK_FAULT=11
absent  f4_skp_05_at_3.0     "$ROOT/r3" 3.0 PHY-SKP-05 $BLK +BLK_FAULT=11
fault   f5_ts_04_at_5.0      "$ROOT/r2" 5.0 PHY-TS-04 $BLK +BLK_FAULT=3
absent  f5_ts_04_at_4.0      "$ROOT/r2" 4.0 PHY-TS-04 $BLK +BLK_FAULT=3
n=$(grep -c . "$ROOT/.ran" 2>/dev/null || echo 0)
[ "$n" -gt 0 ] || { echo "no run executed"; exit 1; }
[ "$fail" = 0 ] && echo "ALL PASS ($n runs)" || echo "$fail FAILURE(S) ($n runs)"
exit "$fail"
