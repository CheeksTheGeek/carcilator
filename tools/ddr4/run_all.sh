#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-DDR4 gate under Carcilator: build and run the reference controller against x8 (8 components) and x16 (4 components)
# DDR4 devices at DDR4-1600, 2400 and 3200, then the negative test. Every run must print `DDR4: PASS (...)` and
# `DDR4 VIOLATIONS: 0`; the negative run must report exactly the violated rule. Exits non-zero otherwise.
# Usage: tools/ddr4/run_all.sh <scratch dir> [widths...] (default: 8 16)
# Env: GRADES (default "DDR4-1600K DDR4-2400R DDR4-3200AA"), NTXN, PD_EVERY, SR_EVERY, NEG_RULES (default "1:tRCD"), NEG_ONLY=1, SKIP_NEG=1,
#      NEG_NTXN (transactions of a negative run, default 300; tRFC needs a refresh: ~1500),
#      BL (0 BL8 | 1 OTF | 2 BC4, default 1), RUN_TIMEOUT (s, default 900), CPUS.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
WIDTHS=${*:-8 16}
GRADES=${GRADES:-"DDR4-1600K DDR4-2400R DDR4-3200AA"}
NTXN=${NTXN:-3000}
PD_EVERY=${PD_EVERY:-700}
SR_EVERY=${SR_EVERY:-1100}
BL=${BL:-1}
NEG_RULES=${NEG_RULES:-"1:tRCD"}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
fail=0
if [ "${NEG_ONLY:-0}" != 1 ]; then
  for w in $WIDTHS; do for g in $GRADES; do
    d=$S/x${w}_${g#DDR4-}
    if ! timeout 3000 "$HERE/tools/ddr4/build.sh" "$w" "$g" "$d" -b "$BL" -G NTXN=$NTXN -G PD_EVERY=$PD_EVERY -G SR_EVERY=$SR_EVERY > "$d.build.log" 2>&1; then
      echo "x$w $g: BUILD FAILED (see $d.build.log)"; fail=1; continue
    fi
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" > "$d.run.log" 2>&1
    pass=$(grep -m1 '^DDR4: PASS' "$d.run.log")
    viol=$(grep -m1 '^DDR4 VIOLATIONS:' "$d.run.log")
    if [ -n "$pass" ] && [ "$viol" = "DDR4 VIOLATIONS: 0" ]; then
      echo "x$w $g: $pass; $viol"
    else
      echo "x$w $g: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fail=1
    fi
  done; done
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  for r in $NEG_RULES; do
    n=${r%%:*}; rule=${r##*:}
    d=$S/neg_${rule}
    if ! timeout 3000 "$HERE/tools/ddr4/build.sh" 16 DDR4-2400R "$d" -b "$BL" -G NTXN=${NEG_NTXN:-300} -G NEG=$n > "$d.build.log" 2>&1; then
      echo "negative $rule: BUILD FAILED"; fail=1; continue
    fi
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" > "$d.run.log" 2>&1
    rules=$(grep -o 'DDR4 [A-Za-z_()0-9]* violated' "$d.run.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
    if [ "$rules" = "$rule " ]; then
      echo "negative $rule: reported exactly $rules(device): $(grep -m1 'DDR4 VIOLATION' "$d.run.log")"
    else
      echo "negative $rule: WRONG rule set: '$rules' (see $d.run.log)"; fail=1
    fi
  done
fi
exit $fail
