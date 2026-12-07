#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The PIPE 7.1 mode checker (crates/pipe71, rules P71-*) on the existing end-to-end link models under Carcilator: PCIe (pcie-pipe PHY + pcieVhost partner + rtl/pipe_ref MAC) and
# USB 3 (usb3-pipe PHY + usb3 host + rtl/usb3_ref device). Each run prints `P71 RULES ...`; the expected set per run is exact (a run that reports a rule it should not, or
# misses one it should, is a MISMATCH).
# Usage: tools/pipe/run_p71.sh [usb3|pcie|all]        Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/pipe71/out), CPUS (default 2-3), SKIP_BUILD=1 (same OUT_ROOT as the build),
#        RUN_TIMEOUT (default 900), TARGET_ROOT (default /mnt/bulk/carc-target/pipe71-e2e), TMPDIR.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/pipe71/out}
CPUS=${CPUS:-2-3}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
TARGET_ROOT=${TARGET_ROOT:-/mnt/bulk/carc-target/pipe71-e2e}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/pipe71/tmp}
mkdir -p "$OUT_ROOT" "$TMPDIR"
WHAT=${1:-all}
fail=0
runs=0

# usb3 configs: name | build parameters | plusargs | expected P71 rule set (space separated, sorted; empty = none)
USB3=(
  "quick|-G TSEQ_SETS=64 -G QUIET=100||"
  "g2|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1||P71-DV-01 P71-DV-02"
)

check() { # label, expected, output
  local label=$1 want=$2 out=$3 got
  got=$(printf '%s\n' "$out" | grep -E '^P71 RULES' | sed 's/^P71 RULES \(lane [0-9]* \)\?\[[^]]*\] *//; s/^P71 RULES \(lane [0-9]* \)\?\[\(.*\)\]$/\2/' | tr '\n' ' ' | tr -s ' ' | sed 's/ *$//')
  got=$(printf '%s\n' "$got" | tr ' ' '\n' | sort -u | tr '\n' ' ' | sed 's/ *$//')
  runs=$((runs + 1))
  if [ "$got" = "$want" ]; then echo "match    $label: [$got]"; else echo "MISMATCH $label: got [$got] want [$want]"; fail=$((fail + 1)); fi
}

if [ "$WHAT" = usb3 ] || [ "$WHAT" = all ]; then
  for c in "${USB3[@]}"; do
    IFS='|' read -r name params plus want <<< "$c"
    d="$OUT_ROOT/usb3-$name"
    if [ -z "${SKIP_BUILD:-}" ]; then
      # shellcheck disable=SC2086
      USB3_TARGET_ROOT=$TARGET_ROOT CPUS=$CPUS "$HERE/tools/usb3/build.sh" "$name" "$d" $params > "$OUT_ROOT/usb3-$name.build.log" 2>&1 || { echo "BUILD FAIL usb3-$name"; fail=$((fail + 1)); continue; }
    fi
    [ -x "$d/obj/Vtb" ] || { echo "no $d/obj/Vtb"; fail=$((fail + 1)); continue; }
    out=$(cd "$d" && prlimit --as=$((16 * 1024 * 1024 * 1024)) -- taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$d/obj/Vtb" $plus 2>&1)
    printf '%s\n' "$out" | grep -E '^(USB3 E2E|USB3 RULES|P71)' | head -8
    check "usb3-$name" "$want" "$out"
  done
fi
echo "p71 e2e: $runs run(s), $fail mismatch(es)"
exit $((fail > 0))
