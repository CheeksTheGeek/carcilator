#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-LPDDR4 gate under Carcilator. For every configuration of the matrix one model is built (tools/lpddr4/build.sh) and run with the reference
# controller: initialization with ZQ calibration, command bus training, write leveling, RD DQ calibration, DQS oscillator, random traffic with
# refresh (REFab and REFpb), power-down, self refresh with data retention, frequency set point switch. Every run must print `LPDDR4: PASS (...)`
# and `LPDDR4 VIOLATIONS: 0`. Then the negative runs: one deliberate one-step violation per controller rule (+NEG=<n> of one already built model)
# must report exactly its rule(s) (the `LPDDR4 RULE-COUNT` lines), no other.
# Usage: tools/lpddr4/run_all.sh <scratch dir>
# Env: CONFIGS ("rate:density:channels ..."), NTXN (default 400), NEG_CONFIG (default 3200:8:1), SKIP_NEG=1, NEG_ONLY=1, RUN_TIMEOUT (s, default 1500).
#      LONG=1: also a soak run of every config (+SEED=7 +NTXN=${LONG_NTXN:-100000}, LONG_TIMEOUT s default 14400) that must PASS with VIOLATIONS: 0.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
CONFIGS=${CONFIGS:-"533:8:1 1600:4:1 2133:16:1 3200:8:2 3733:8:1 4267:8:1 3200:1:1 3200:8:1:byte 2133:4:1:byte"}
NTXN=${NTXN:-400}
NEG_CONFIG=${NEG_CONFIG:-3200:8:1}
RUN_TIMEOUT=${RUN_TIMEOUT:-1500}
# id:expected rules (comma separated, as printed by the device)
NEG_RULES=${NEG_RULES:-"1:tRCD 2:tRPpb 3:tRAS 4:tRRD 5:tCCD 6:tWTR 7:tRFCab 9:tWR 11:tMRD 12:tMRW 13:tZQCAL 14:tZQLAT 15:tZQRESET 16:tMRR 17:STATE 18:CMD(sequence) 19:MR(reserved) 20:tPPD 21:tRFCpb 22:tpbR2pbR 23:tFC 24:tVRCG 25:tCKE 26:tXSR 27:tRTP 28:tRPab 29:tRTW 30:DQS(differential) 31:tRFMab 32:tRFMpb 33:RFM(RAAMMT)"}
# byte mode (x8) die: configurations with a fourth field `byte` run CBT mode 2 (§4.28.2.2) and the termination checks; NEG ids 40-45 are its deliberate violations
NEG_BYTE_CONFIG=${NEG_BYTE_CONFIG:-3200:8:1:byte}
NEG_RULES_BYTE=${NEG_RULES_BYTE:-"40:tCACD 41:tDQSICYC 42:tDQSICYC 43:tHZ2VREF 44:tCBTRTW 45:CBT(mode)"}
fail=0

build() {
  local d=$1 rate=$2 dens=$3 ch=$4 byte=${5:-}
  [ -x "$d/obj/Vtb" ] && return 0
  local b=(); [ "$byte" = byte ] && b=(--byte)
  timeout 3000 "$HERE/tools/lpddr4/build.sh" "$rate" "$dens" "$ch" "$d" "${b[@]}" -G NTXN=$NTXN -G RFM=${RFM:-8} > "$d.build.log" 2>&1
}

if [ -z "${NEG_ONLY:-}" ]; then
  for c in $CONFIGS; do
    IFS=: read -r rate dens ch byte <<< "$c"
    d="$S/r${rate}_d${dens}_c${ch}${byte:+_$byte}"
    build "$d" "$rate" "$dens" "$ch" "$byte"
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" > "$d.run.log" 2>&1
    pass=$(grep -m1 '^LPDDR4: PASS' "$d.run.log")
    viol=$(grep -m1 '^LPDDR4 VIOLATIONS:' "$d.run.log")
    if [ -n "$pass" ] && [ "$viol" = "LPDDR4 VIOLATIONS: 0" ]; then
      echo "LPDDR4-$rate ${dens}Gb x$ch${byte:+ $byte mode}: $pass; $viol"
    else
      echo "LPDDR4-$rate ${dens}Gb x$ch: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fail=1
    fi
    if [ "${LONG:-0}" = 1 ]; then
      timeout "${LONG_TIMEOUT:-14400}" "$d/obj/Vtb" +SEED=7 +NTXN="${LONG_NTXN:-100000}" > "$d.long.log" 2>&1
      pass=$(grep -m1 '^LPDDR4: PASS' "$d.long.log"); viol=$(grep -m1 '^LPDDR4 VIOLATIONS:' "$d.long.log")
      if [ -n "$pass" ] && [ "$viol" = "LPDDR4 VIOLATIONS: 0" ]; then echo "LPDDR4-$rate ${dens}Gb x$ch long: $pass; $viol"
      else echo "LPDDR4-$rate ${dens}Gb x$ch long: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.long.log)"; fail=1; fi
    fi
  done
fi

# SEED_REGRESS=1: the controller's cycle counter wrapped at 2^31 ps (2.147 ms): refresh stalled after that point of a run. LPDDR4-533 +NTXN=10000 +SEED=1 runs
# 2.7 ms and must PASS with VIOLATIONS: 0.
if [ "${SEED_REGRESS:-0}" = 1 ]; then
  d="$S/r533_d8_c1"
  build "$d" 533 8 1
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +SEED=1 +NTXN=10000 > "$d.regress.log" 2>&1
  pass=$(grep -m1 '^LPDDR4: PASS' "$d.regress.log"); viol=$(grep -m1 '^LPDDR4 VIOLATIONS:' "$d.regress.log")
  if [ -n "$pass" ] && [ "$viol" = "LPDDR4 VIOLATIONS: 0" ]; then echo "cycle counter regression (533, +NTXN=10000): $pass; $viol"; else echo "cycle counter regression: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.regress.log)"; fail=1; fi
  # two channels: the controller that finished first stopped refreshing its die while the other (different power-down / self refresh cadence) went on, so a long
  # run ended with 9 x tREFI without a REFab (tREFI(postpone)). 3200:8:2 +SEED=7 +NTXN=40000 reproduced it.
  d="$S/r3200_d8_c2"
  build "$d" 3200 8 2
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +SEED=7 +NTXN=40000 > "$d.regress.log" 2>&1
  pass=$(grep -m1 '^LPDDR4: PASS' "$d.regress.log"); viol=$(grep -m1 '^LPDDR4 VIOLATIONS:' "$d.regress.log")
  if [ -n "$pass" ] && [ "$viol" = "LPDDR4 VIOLATIONS: 0" ]; then echo "two-channel refresh regression (3200 x2, +SEED=7 +NTXN=40000): $pass; $viol"; else echo "two-channel refresh regression: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.regress.log)"; fail=1; fi
fi

if [ -z "${SKIP_NEG:-}" ]; then
  IFS=: read -r rate dens ch <<< "$NEG_CONFIG"
  d="$S/r${rate}_d${dens}_c${ch}"
  build "$d" "$rate" "$dens" "$ch"
  for e in $NEG_RULES; do
    n=${e%%:*}; want=${e#*:}
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG="$n" > "$d.neg$n.log" 2>&1
    got=$(grep '^LPDDR4 RULE-COUNT' "$d.neg$n.log" | sed 's/^LPDDR4 RULE-COUNT \[[^]]*\] //; s/: [0-9]*$//' | sort -u | paste -sd, -)
    want_s=$(echo "$want" | tr ',' '\n' | sort -u | paste -sd, -)
    if grep -q '^LPDDR4 NEG-UNKNOWN' "$d.neg$n.log"; then
      echo "NEG $n: FAILED: the controller has no such deliberate violation (see $d.neg$n.log)"; fail=1
    elif [ "$got" = "$want_s" ]; then
      echo "NEG $n: reports exactly $got"
    else
      echo "NEG $n: FAILED: reported '$got', expected '$want_s' (see $d.neg$n.log)"; fail=1
    fi
  done
fi
if [ -z "${SKIP_NEG:-}" ]; then
  IFS=: read -r brate bdens bch bbyte <<< "$NEG_BYTE_CONFIG"
  bd="$S/r${brate}_d${bdens}_c${bch}${bbyte:+_$bbyte}"
  build "$bd" "$brate" "$bdens" "$bch" "$bbyte"
  for e in $NEG_RULES_BYTE; do
    n=${e%%:*}; want=${e#*:}
    timeout "$RUN_TIMEOUT" "$bd/obj/Vtb" +NEG="$n" > "$bd.neg$n.log" 2>&1
    got=$(grep '^LPDDR4 RULE-COUNT' "$bd.neg$n.log" | sed 's/^LPDDR4 RULE-COUNT \[[^]]*\] //; s/: [0-9]*$//' | sort -u | paste -sd, -)
    want_s=$(echo "$want" | tr ',' '\n' | sort -u | paste -sd, -)
    if [ "$got" = "$want_s" ]; then
      echo "NEG $n (byte mode): reports exactly $got"
    else
      echo "NEG $n (byte mode): FAILED: reported '$got', expected '$want_s' (see $bd.neg$n.log)"; fail=1
    fi
  done
fi
if [ -z "${SKIP_NEG:-}" ]; then
  # gate self-test: a bogus NEG id must be rejected by the controller, report no rule, and so fail an expectation naming a rule
  NEG_BOGUS=${NEG_BOGUS:-99}
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG="$NEG_BOGUS" > "$d.neg$NEG_BOGUS.log" 2>&1
  if grep -q '^LPDDR4 NEG-UNKNOWN' "$d.neg$NEG_BOGUS.log" && ! grep -q '^LPDDR4 RULE-COUNT' "$d.neg$NEG_BOGUS.log"; then
    echo "NEG $NEG_BOGUS (bogus id): rejected as expected"
  else
    echo "NEG $NEG_BOGUS (bogus id): FAILED: the gate accepted an id that does not exist (see $d.neg$NEG_BOGUS.log)"; fail=1
  fi
fi
[ $fail = 0 ] && echo "E2E-LPDDR4: ALL PASS" || echo "E2E-LPDDR4: FAILURES"
exit $fail
