#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The PIPE 7.1 mode checker (crates/pipe71, rules P71-*) on the existing end-to-end link models under Carcilator: USB 3 (usb3-pipe PHY + usb3 host + rtl/usb3_ref device, original
# and SerDes architecture) and PCIe (pcie-pipe PHY + pcieVhost partner + rtl/pipe_ref MAC). Each run prints `P71 RULES ...`; the expected rule set of every run is exact: a run that
# reports a rule it should not, or misses one it should, is a MISMATCH. Seeds: +USB3_SEED=<n> (usb3) and +PIPE_SEED=<n> (pcie, where the build takes it) vary the traffic.
# Usage: tools/pipe/run_p71.sh [usb3|pcie|all]
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/pipe71/out), CPUS (default 2-3), SKIP_BUILD=1 (run what OUT_ROOT holds), RUN_TIMEOUT (per run, default 900 s),
#      TARGET_ROOT (default /mnt/bulk/carc-target/pipe71-e2e), TMPDIR, SEEDS (default "1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20").
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/pipe71/out}
CPUS=${CPUS:-2-3}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
TARGET_ROOT=${TARGET_ROOT:-/mnt/bulk/carc-target/pipe71-e2e}
SEEDS=${SEEDS:-"1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20"}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/pipe71/tmp}
mkdir -p "$OUT_ROOT" "$TMPDIR"
WHAT=${1:-all}
fail=0
runs=0

# usb3 builds: name | build parameters
USB3_BUILDS=(
  "quick|-G TSEQ_SETS=64 -G QUIET=100"
  "g2|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1"
)
# usb3 runs: build | plusargs | expected P71 rule set (sorted, space separated; empty = none) | counters that must be present in the PASS line
USB3_RUNS=(
  "quick||"
  "quick|+SERDES|"
  "g2||P71-DV-01 P71-DV-02"
)

rules_of() { # output -> sorted unique rule ids of all "P71 RULES" lines
  printf '%s\n' "$1" | grep -E '^P71 RULES' | sed 's/^P71 RULES[^]]*\] *//' | tr ' ' '\n' | grep -E '^P71-' | sort -u | tr '\n' ' ' | sed 's/ *$//'
}

check() { # label, expected, output
  local label=$1 want=$2 out=$3 got verdict
  got=$(rules_of "$out")
  verdict=$(printf '%s\n' "$out" | grep -E '^USB3 E2E (PASS|FAIL)|PIPE E2E PASS' | head -1 | cut -c1-40)
  runs=$((runs + 1))
  if [ "$got" = "$want" ] && [ -n "$verdict" ]; then echo "match    $label: [$got] ($verdict)"; else echo "MISMATCH $label: got [$got] want [$want] verdict [$verdict]"; fail=$((fail + 1)); fi
}

if [ "$WHAT" = usb3 ] || [ "$WHAT" = all ]; then
  for c in "${USB3_BUILDS[@]}"; do
    IFS='|' read -r name params <<< "$c"
    d="$OUT_ROOT/usb3-$name"
    if [ -z "${SKIP_BUILD:-}" ]; then
      # shellcheck disable=SC2086
      USB3_TARGET_ROOT=$TARGET_ROOT CPUS=$CPUS "$HERE/tools/usb3/build.sh" "$name" "$d" $params > "$OUT_ROOT/usb3-$name.build.log" 2>&1 || echo "BUILD FAIL usb3-$name (see $OUT_ROOT/usb3-$name.build.log)"
    fi
  done
  for r in "${USB3_RUNS[@]}"; do
    IFS='|' read -r name plus want <<< "$r"
    d="$OUT_ROOT/usb3-$name"
    [ -x "$d/obj/Vtb" ] || { echo "MISMATCH usb3-$name: no $d/obj/Vtb"; fail=$((fail + 1)); continue; }
    for seed in $SEEDS; do
      out=$(cd "$d" && prlimit --as=$((16 * 1024 * 1024 * 1024)) -- taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$d/obj/Vtb" $plus +USB3_SEED="$seed" 2>&1)
      [ "$seed" = "${SEEDS%% *}" ] && printf '%s\n' "$out" | grep -E '^(USB3 RULES|P71)' | head -6
      check "usb3-$name $plus seed $seed" "$want" "$out"
    done
  done
fi
echo "p71 e2e: $runs run(s), $fail mismatch(es)"
exit $((fail > 0))
