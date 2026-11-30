#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-GDDR6 gate under Carcilator. For every grade one model is built (tools/gddr6/build.sh) and run with the random-traffic reference controller.
# Every run must print `GDDR6: PASS (...)` and `GDDR6 VIOLATIONS: 0` (writes and reads compared beat by beat, the EDC of every burst compared with the
# CRC computed by the testbench). Then the negative runs: one deliberate one-clock violation per controller rule (+NEG=<n>) of one built model must
# report exactly that rule and no other.
# Usage: tools/gddr6/run_all.sh <scratch dir>
# Env: GRADES (default "G12 G14 G16 G18 G20"), DENS (default 16), NTXN (default 400), NEG_RULES, RUN_TIMEOUT (s, default 900)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
GRADES=${GRADES:-"G12 G14 G16 G18 G20"}
DENS=${DENS:-16}
NTXN=${NTXN:-400}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
NEG_RULES=${NEG_RULES:-"1:tRCDRD 2:tRCDWR 3:tRAS 4:tRP 5:tWR 6:tRTP 7:tRFC 8:WCK2CK(trained)"}
fail=0
for g in $GRADES; do
  d="$S/$g"
  if [ ! -x "$d/obj/Vtb" ]; then
    mkdir -p "$d"
    timeout 3000 "$HERE/tools/gddr6/build.sh" "$DENS" "$g" "$d" -G NTXN=$NTXN > "$d.build.log" 2>&1 || { echo "$g: BUILD FAILED (see $d.build.log)"; fail=1; continue; }
  fi
  timeout "$RUN_TIMEOUT" taskset -c 1-15,17-31 "$d/obj/Vtb" > "$d.run.log" 2>&1
  pass=$(grep -m1 '^GDDR6: PASS' "$d.run.log")
  viol=$(grep -m1 '^GDDR6 VIOLATIONS:' "$d.run.log")
  if [ -n "$pass" ] && [ "$viol" = "GDDR6 VIOLATIONS: 0" ]; then echo "$g: $pass; $viol"; else echo "$g: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fail=1; fi
done
d="$S/$(echo $GRADES | awk '{print $1}')"
for nr in $NEG_RULES; do
  n=${nr%%:*}; rule=${nr#*:}
  timeout "$RUN_TIMEOUT" taskset -c 1-15,17-31 "$d/obj/Vtb" +NEG=$n > "$d.neg$n.log" 2>&1
  rules=$(grep '^GDDR6 RULE-COUNT' "$d.neg$n.log" | sed 's/.*\] //; s/: [0-9]*$//' | sort -u)
  if [ "$rules" = "$rule" ]; then echo "NEG $n: caught by exactly $rule"; else echo "NEG $n: FAILED expected only '$rule', got '$(echo $rules | tr '\n' ' ')' (see $d.neg$n.log)"; fail=1; fi
done
[ $fail = 0 ] && echo "E2E-GDDR6: ALL PASS" || { echo "E2E-GDDR6: FAILURES"; exit 1; }
