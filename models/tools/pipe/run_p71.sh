#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The PIPE 7.1 mode checker (crates/pipe71, rules P71-*) on the existing end-to-end link models under Carcilator: USB 3 (usb3-pipe PHY + usb3 host + rtl/usb3_ref device, original
# and SerDes architecture) and PCIe (pcie-pipe PHY + pcieVhost partner + rtl/pipe_ref MAC). Each run prints `P71 RULES ...`; the expected rule set of every run is exact: a run that
# reports a rule it should not, or misses one it should, is a MISMATCH. Seeds: +USB3_SEED=<n> (usb3) and +PIPE_SEED=<n> (pcie, where the build takes it) vary the traffic.
# Usage: tools/pipe/run_p71.sh [usb3|pcie|all]
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/pipe71/out), CPUS (default 2-3), SKIP_BUILD=1 (run what OUT_ROOT holds), RUN_TIMEOUT (per run, default 900 s),
#      TARGET_ROOT (default /mnt/bulk/carc-target/pipe71-e2e), ONLY=<usb3 build name> (run only that build's runs), TMPDIR, SEEDS (default "1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20").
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
gaps=0

# usb3 builds: name | build parameters
USB3_BUILDS=(
  "quick|-G TSEQ_SETS=64 -G QUIET=100"
  "g2|-G TSEQ_SETS=64 -G QUIET=100 -G NEG=1"
)
# usb3 runs: build | plusargs | expected P71 rule set (sorted, space separated; empty = none) | expected USB3 E2E verdict | class | seeds (all = every seed of SEEDS, one = the first)
#   class `pass`: counted as a pass when the P71 set and the verdict are exactly as written.
#   class `gap`: the run is expected to show a KNOWN GAP of the model against PIPE 7.1 (the checker is right, the model is not yet 7.1); it is counted apart and never as a pass.
USB3_RUNS=(
  "quick|||PASS|pass|all"
  "quick|+SERDES||PASS|pass|all"
  "quick|+SERDES +USB3_PHYFAULT=9|P71-SDS-02|PASS|pass|one"
  "g2|||PASS|gap|one"
  "g2|+FAULT=28 +USB3_SIZES=64|P71-RATE-03|FAIL|gap|one"
)
# the known gap of the g2 runs (README findings 2): 10 GT/s PCLK = byte time with every byte valid, PIPE 8.28 wants gaps; added to every g2 expectation
G2_GAP="P71-DV-01 P71-DV-02"

rules_of() { # output -> sorted unique rule ids of all "P71 RULES" lines
  printf '%s\n' "$1" | grep -E '^P71 RULES' | sed 's/^P71 RULES[^]]*\] *//' | tr ' ' '\n' | grep -E '^P71-' | sort -u | tr '\n' ' ' | sed 's/ *$//'
}

check() { # label, expected rules, expected verdict, class, output
  local label=$1 want=$2 wverdict=$3 class=$4 out=$5 got verdict has
  got=$(rules_of "$out")
  has=$(printf '%s\n' "$out" | grep -c -E '^P71 RULES')
  verdict=$(printf '%s\n' "$out" | grep -E '^USB3 E2E (PASS|FAIL)' | head -1 | awk '{print $3}')
  if [ "$class" = gap ]; then want=$(printf '%s %s\n' "$G2_GAP" "$want" | tr ' ' '\n' | grep -E '^P71-' | sort -u | tr '\n' ' ' | sed 's/ *$//'); fi
  if [ "$has" -ge 1 ] && [ "$got" = "$want" ] && [ "$verdict" = "$wverdict" ]; then
    if [ "$class" = gap ]; then gaps=$((gaps + 1)); echo "KNOWN-GAP $label: [$got] verdict $verdict"; else runs=$((runs + 1)); echo "match     $label: [$got] verdict $verdict"; fi
  else
    fail=$((fail + 1)); echo "MISMATCH  $label: got [$got] want [$want] verdict [$verdict] want [$wverdict] P71 lines $has"
  fi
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
    IFS='|' read -r name plus want wverdict class seeds <<< "$r"
    [ -n "${ONLY:-}" ] && [ "$name" != "$ONLY" ] && continue
    d="$OUT_ROOT/usb3-$name"
    [ -x "$d/obj/Vtb" ] || { echo "MISMATCH usb3-$name: no $d/obj/Vtb"; fail=$((fail + 1)); continue; }
    list=$SEEDS; [ "$seeds" = one ] && list=${SEEDS%% *}
    for seed in $list; do
      out=$(cd "$d" && prlimit --as=$((16 * 1024 * 1024 * 1024)) -- taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$d/obj/Vtb" $plus +USB3_SEED="$seed" 2>&1)
      [ "$seed" = "${SEEDS%% *}" ] && printf '%s\n' "$out" | grep -E '^(USB3 RULES|P71)' | head -6
      check "usb3-$name $plus seed $seed" "$want" "$wverdict" "$class" "$out"
    done
  done
fi

# PCIe (original architecture, 8-bit, PCLK as PHY input, up to 5.0 GT/s): build | plusargs | expected P71 rule set | class
#   `pass`: exactly that set. Faults the existing matrix (run_faults.sh) injects; a fault whose rule lives only in pcie-pipe (data-valid cadence, receive status, message-bus
#   acknowledges, TxCompliance) is outside the P71 catalogue and expects the empty set; a MAC fault that cascades into a second genuine violation lists both (`PIPE_MAC_FAULT=14`:
#   the SV MAC changes PowerDown before the PhyStatus and then also leaves TxElecIdle low in P1).
PCIE_RUNS=(
  "|"
  "+PIPE_MAC_FAULT=1|P71-CFG-03"
  "+PIPE_MAC_FAULT=2|P71-RATE-01"
  "+PIPE_MAC_FAULT=3|P71-RATE-03"
  "+PIPE_MAC_FAULT=4|P71-RATE-03"
  "+PIPE_MAC_FAULT=5|P71-PWR-04"
  "+PIPE_MAC_FAULT=6|P71-PWR-02"
  "+PIPE_MAC_FAULT=7|P71-PWR-04"
  "+PIPE_MAC_FAULT=8|P71-DET-02"
  "+PIPE_MAC_FAULT=9|"
  "+PIPE_MAC_FAULT=10|"
  "+PIPE_MAC_FAULT=11|P71-RST-01 P71-RST-02"
  "+PIPE_MAC_FAULT=12|P71-RST-02"
  "+PIPE_MAC_FAULT=13|"
  "+PIPE_MAC_FAULT=14|P71-PWR-03 P71-PWR-04"
  "+PIPE_PHY_FAULT=no_phystatus_rate|P71-RATE-07"
  "+PIPE_PHY_FAULT=phystatus_two_cycles|P71-PWR-07 P71-RATE-07"
  "+PIPE_PHY_FAULT=spurious_phystatus|P71-PWR-07"
  "+PIPE_PHY_FAULT=detect_bad_rxstatus|P71-DET-01"
  "+PIPE_PHY_FAULT=rxdv_without_rxvalid|"
  "+PIPE_PHY_FAULT=rxdv_wrong_rate|"
  "+PIPE_PHY_FAULT=rxvalid_in_idle|"
  "+PIPE_PHY_FAULT=standby_status_stuck|"
)

if [ "$WHAT" = pcie ] || [ "$WHAT" = all ]; then
  d="$OUT_ROOT/pcie-g2in"
  if [ -z "${SKIP_BUILD:-}" ]; then
    PIPE_TARGET_ROOT=$TARGET_ROOT CPUS=$CPUS "$HERE/tools/pipe/build.sh" "$d" 1 in > "$OUT_ROOT/pcie-g2in.build.log" 2>&1 || echo "BUILD FAIL pcie-g2in (see $OUT_ROOT/pcie-g2in.build.log)"
  fi
  if [ -x "$d/obj/Vtb" ]; then
    for r in "${PCIE_RUNS[@]}"; do
      IFS='|' read -r plus want <<< "$r"
      out=$(cd "$d" && prlimit --as=$((16 * 1024 * 1024 * 1024)) -- taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$d/obj/Vtb" $plus +PIPE_STOP_ON_VIOLATION=0 2>&1)
      got=$(printf '%s\n' "$out" | grep -E '^P71 RULES' | sed 's/^P71 RULES[^[]*\[//; s/\]//' | tr ' ' '\n' | grep -E '^P71-' | sort -u | tr '\n' ' ' | sed 's/ *$//')
      has=$(printf '%s\n' "$out" | grep -c -E '^P71 RULES')
      if [ -z "$plus" ] && ! printf '%s\n' "$out" | grep -q 'PIPE E2E PASS'; then has=0; fi
      if [ "$has" -ge 1 ] && [ "$got" = "$want" ]; then runs=$((runs + 1)); echo "match     pcie $plus: [$got]"; else fail=$((fail + 1)); echo "MISMATCH  pcie $plus: got [$got] want [$want] P71 lines $has"; fi
    done
  else
    echo "MISMATCH pcie: no $d/obj/Vtb"; fail=$((fail + 1))
  fi
fi
echo "p71 e2e: $runs pass run(s), $gaps known-gap run(s) (not passes), $fail mismatch(es)"
exit $((fail > 0))
