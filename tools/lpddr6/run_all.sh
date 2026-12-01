#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-LPDDR6 gate: build the testbench at several data rates (2 sub-channel controllers + the foreign device model under Carcilator), require
# `LPDDR6: PASS` and `LPDDR6 VIOLATIONS: 0` at each, then one run per controller rule with +NEG=<n> (the controller shortens that rule's limit by
# one command slot the first time it is the binding term): the run must print NEG-FIRED and the device must report exactly that rule (and no other).
# Usage: tools/lpddr6/run_all.sh <scratch dir>        Env: RATES (list of "density:tck:band"), NEG_ONLY=1, SKIP_NEG=1, CPUS
#      LONG=1: also a soak run at every rate (+SEED=7 +NTXN=${LONG_NTXN:-50000} per sub-channel, LONG_TIMEOUT s default 14400) that must PASS with VIOLATIONS: 0.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=${1:?scratch dir}
mkdir -p "$S"
CPUS=${CPUS:-1-15,17-31}
RATES=${RATES:-"16:2500:1 16:1252:4 16:628:9"}
NEG_RATE=${NEG_RATE:-16:2500:1}
NEG_RATE2=${NEG_RATE2:-16:628:9}       # tRRD and tFAW can only be violated where they exceed the smallest command spacing (4 / 16 / 4 nCK)
NEG_RULES2="5:tRRD 6:tFAW+tRRD 15:tdbR2act 56:tXPNT"   # NEG 6: the fifth ACT one slot early also breaks tRRD (declared shadow of the same event)
# data-path variants (MR3 DBI / MR23 link ECC): one run each; the negative runs of the write DBI ones rule (61) and of the prohibited MR3 / MR23 combination (62) use the dbi build
VARIANTS=${VARIANTS:-"dbi ecc edc mixa mixb"}
NEG_RULES_DBI="61:WR-DBI(ones) 62:MR(combination)"
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
# NEG id : rule name printed by the device (the controller term that is shortened)
NEG_RULES="37:tCBTWCKPRE 38:tWCK2DQ11H 39:tDQ11HWCK 40:tDQ11FSP 41:tDQ112DQ 42:tDStrain 43:tDHtrain 44:tDQ9PW 45:tRST2CBT 46:tVREFCA(train) 47:tCA2DQ10L 48:tCBTRTW 49:TRAIN(sequence) 50:tVREFCS(train) 51:tWLVWCKON 52:tWLV_Write 53:tWLVWCKOFF 54:OSC(state) 55:OSC(lost) 57:tSRECK 58:tCSLCK 59:tCKSSR 60:tDQ11HCK 34:tVREFCA 35:tVREFDQ 36:tVREFCS 1:tRCDr 2:tRCDw 3:tRAS 4:tRPpb 7:tCCD 8:tWTR_L 9:tWTR_S 10:tRTW 11:nRTP 12:nWTP 14:tRFCdb 16:tSR 17:tXSR 18:tRPab 20:tPPD 21:tMRW 22:tMRR 23:RDA->ACT 24:WRA->ACT 29:tRFCab 31:tdbR2dbR_S 32:tdbR2dbR_L 33:tMRD"
fail=0
build() { # dir density tck band
  CPUS=$CPUS "$HERE/tools/lpddr6/build.sh" "$2" "$3" "$4" "$1" > "$1.build.log" 2>&1
}
if [ "${NEG_ONLY:-0}" != 1 ]; then
  for r in $RATES; do
    IFS=: read -r dens tck band <<< "$r"
    d=$S/d${dens}_t${tck}
    if ! build "$d" "$dens" "$tck" "$band"; then echo "$r: BUILD FAILED (see $d.build.log)"; fail=1; continue; fi
    timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" > "$d.log" 2>&1
    pass=$(grep -c '^LPDDR6: PASS' "$d.log"); viol=$(grep -o 'LPDDR6 VIOLATIONS: [0-9]*' "$d.log" | tail -1)
    flows=$(grep -c '^LPDDR6 SC[01] FLOWS: 1 1 1 1 1 1$' "$d.log")
    if [ "$pass" = 1 ] && [ "$viol" = "LPDDR6 VIOLATIONS: 0" ] && [ "$flows" = 2 ]; then echo "e2e ${dens}Gb tCK ${tck} ps band $band: $(grep '^LPDDR6: PASS' "$d.log")  $viol; all six training / clock-stop flows ran on both sub-channels"
    else echo "e2e ${dens}Gb tCK ${tck} ps band $band: FAILED ($(grep -m1 '^LPDDR6: ' "$d.log"), $viol; see $d.log)"; fail=1; fi
    if [ "${LONG:-0}" = 1 ]; then
      timeout "${LONG_TIMEOUT:-14400}" taskset -c "$CPUS" "$d/obj/Vtb" +SEED=7 +NTXN="${LONG_NTXN:-50000}" > "$d.long.log" 2>&1
      pass=$(grep -c '^LPDDR6: PASS' "$d.long.log"); viol=$(grep -o 'LPDDR6 VIOLATIONS: [0-9]*' "$d.long.log" | tail -1)
      if [ "$pass" = 1 ] && [ "$viol" = "LPDDR6 VIOLATIONS: 0" ]; then echo "e2e ${dens}Gb tCK ${tck} ps band $band long: $(grep '^LPDDR6: PASS' "$d.long.log")  $viol"
      else echo "e2e ${dens}Gb tCK ${tck} ps band $band long: FAILED ($(grep -m1 '^LPDDR6: ' "$d.long.log"), $viol; see $d.long.log)"; fail=1; fi
    fi
  done
fi
if [ "${NEG_ONLY:-0}" != 1 ]; then
  IFS=: read -r dens tck band <<< "$NEG_RATE"
  for v in $VARIANTS; do
    d=$S/d${dens}_t${tck}_$v
    if [ ! -x "$d/obj/Vtb" ]; then CPUS=$CPUS "$HERE/tools/lpddr6/build.sh" "$dens" "$tck" "$band" "$d" -v "$v" > "$d.build.log" 2>&1 || { echo "variant $v: BUILD FAILED (see $d.build.log)"; fail=1; continue; }; fi
    timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" > "$d.log" 2>&1
    pass=$(grep -c '^LPDDR6: PASS' "$d.log"); viol=$(grep -o 'LPDDR6 VIOLATIONS: [0-9]*' "$d.log" | tail -1)
    if [ "$pass" = 1 ] && [ "$viol" = "LPDDR6 VIOLATIONS: 0" ]; then echo "variant $v (tCK ${tck} ps): $(grep '^LPDDR6: PASS' "$d.log")  $viol"; else echo "variant $v: FAILED (see $d.log)"; fail=1; fi
  done
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  IFS=: read -r dens tck band <<< "$NEG_RATE"
  d=$S/d${dens}_t${tck}_dbi
  for r in $NEG_RULES_DBI; do
    n=${r%%:*}; rule=${r#*:}
    [ -x "$d/obj/Vtb" ] || break
    timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" +NEG=$n > "$d.neg$n.log" 2>&1
    fired=$(grep -c 'NEG-FIRED' "$d.neg$n.log")
    rules=$(grep -o 'LPDDR6 VIOLATION \[[^]]*\] [^ ]* violated' "$d.neg$n.log" | awk '{print $4}' | sort -u | tr '\n' ' ')
    case "$rules" in
      "$rule ") echo "negative NEG=$n $rule (dbi variant): fired=$fired, device reported: ${rules}" ;;
      *) echo "negative NEG=$n $rule (dbi variant): NOT REPORTED (fired=$fired, got: '${rules}'; see $d.neg$n.log)"; fail=1 ;;
    esac
  done
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  IFS=: read -r dens tck band <<< "$NEG_RATE"
  d=$S/d${dens}_t${tck}
  [ -x "$d/obj/Vtb" ] || build "$d" "$dens" "$tck" "$band" || { echo "negative runs: BUILD FAILED"; exit 1; }
  for r in $NEG_RULES; do
    n=${r%%:*}; rule=${r#*:}
    timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" +NEG=$n > "$d.neg$n.log" 2>&1
    fired=$(grep -c 'NEG-FIRED' "$d.neg$n.log")
    rules=$(grep -o 'LPDDR6 VIOLATION \[[^]]*\] [^ ]* violated' "$d.neg$n.log" | awk '{print $4}' | sort -u | tr '\n' ' ')
    case "$rules" in
      "$rule ") echo "negative NEG=$n $rule: fired=$fired, device reported: ${rules}" ;;
      *) echo "negative NEG=$n $rule: NOT REPORTED (fired=$fired, got: '${rules}'; see $d.neg$n.log)"; fail=1 ;;
    esac
  done
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  IFS=: read -r dens tck band <<< "$NEG_RATE2"
  d=$S/d${dens}_t${tck}
  [ -x "$d/obj/Vtb" ] || build "$d" "$dens" "$tck" "$band" || { echo "negative runs: BUILD FAILED"; exit 1; }
  for r in $NEG_RULES2; do
    n=${r%%:*}; rule=${r#*:}
    timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" +NEG=$n > "$d.neg$n.log" 2>&1
    fired=$(grep -c 'NEG-FIRED' "$d.neg$n.log")
    rules=$(grep -o 'LPDDR6 VIOLATION \[[^]]*\] [^ ]* violated' "$d.neg$n.log" | awk '{print $4}' | sort -u | tr '\n' ' ')
    want=$(echo "${rule//+/ }" | tr ' ' '\n' | sort | tr '\n' ' ')
    case "$rules" in
      "$want") echo "negative NEG=$n $rule (tCK $tck): fired=$fired, device reported: ${rules}" ;;
      *) echo "negative NEG=$n $rule (tCK $tck): NOT REPORTED (fired=$fired, got: '${rules}'; see $d.neg$n.log)"; fail=1 ;;
    esac
  done
fi
exit $fail
