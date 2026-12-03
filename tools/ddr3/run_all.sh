#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-DDR3 gate under Carcilator. For every (width, speed bin) of the matrix one model is built (tools/ddr3/build.sh) and run with the reference
# controller (init, MRS, ZQCL, write leveling against a fly-by clock skew, MPR read, random BL8 / BC4 traffic with a scoreboard, DM, auto precharge,
# static + dynamic ODT, refresh with ZQCS, precharge / active power down, self refresh). Every run must print `DDR3: PASS (...)` and
# `DDR3 VIOLATIONS: 0`. Then the negative runs: one deliberate one-clock violation per controller rule (+NEG=<n> of one already built model) must
# report exactly its rule.
# Usage: tools/ddr3/run_all.sh <scratch dir> [matrix entries <width>:<bin> ...]
# Env: NTXN (random transactions, default 3000), PD_EVERY (default 300), SR_EVERY (default 500), BL (0 BL8 | 1 OTF | 2 BC4, default 1),
#      NEG_MODEL (width:bin of the negative runs, default 16:DDR3-1600K), SKIP_NEG=1, NEG_ONLY=1, RUN_TIMEOUT (s, default 900).
#      LONG=1: also a soak run of every built model (+NTXN=${LONG_NTXN:-300000}, default PD / SR cadence, LONG_TIMEOUT s default 14400) that must PASS with
#      VIOLATIONS: 0, and a +REFPD=1 / +REFPD=2 run (power down / self refresh straight after a refresh: the tRFC coincidence the soak found).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
MATRIX=${*:-"4:DDR3-1600K 8:DDR3-800D 8:DDR3-1066F 8:DDR3-1333H 8:DDR3-1600K 8:DDR3-1866M 8:DDR3-2133N 16:DDR3-1333H 16:DDR3-1600K 16:DDR3-2133N"}
NTXN=${NTXN:-3000}
PD_EVERY=${PD_EVERY:-300}
SR_EVERY=${SR_EVERY:-500}
BL=${BL:-1}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
NEG_MODEL=${NEG_MODEL:-16:DDR3-1600K}
NEG_RULES=${NEG_RULES:-"1:tRCD 2:tRP 3:tRAS 4:tRRD 5:tFAW 6:tCCD 7:tWTR 8:tWR 9:tRTP 10:tRFC 11:tMRD 12:tMOD 13:tXS 14:tXP 15:tZQCS 16:ODTH 17:tDLLK 18:tDAL 19:tWLMRD 20:tCKESR 21:tPD 22:tRDPDEN"}
fail=0
COMMON=(-b "$BL" -G NTXN=$NTXN -G PD_EVERY=$PD_EVERY -G SR_EVERY=$SR_EVERY)

build() {
  local d=$1; shift
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  timeout 3000 "$HERE/tools/ddr3/build.sh" "$1" "$2" "$d" "${COMMON[@]}" "${@:3}" > "$d.build.log" 2>&1
}

run_pass() {
  local label=$1 d=$2 pass viol
  prlimit --as=$((16 * 1024 * 1024 * 1024)) -- timeout "$RUN_TIMEOUT" "$d/obj/Vtb" ${3:-} > "$d.run.log" 2>&1
  pass=$(grep -m1 '^DDR3: PASS' "$d.run.log")
  viol=$(grep -m1 '^DDR3 VIOLATIONS:' "$d.run.log")
  if [ -n "$pass" ] && [ "$viol" = "DDR3 VIOLATIONS: 0" ]; then
    echo "$label: $pass; $viol"
  else
    echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fail=1
  fi
}

run_long() {
  local label=$1 d=$2
  RUN_TIMEOUT=${LONG_TIMEOUT:-14400} run_pass "$label long" "$d" "+NTXN=${LONG_NTXN:-300000}"
}

run_neg() {
  local label=$1 d=$2 n=$3 rule=$4 rules
  prlimit --as=$((16 * 1024 * 1024 * 1024)) -- timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG=$n +NTXN=100 ${5:-} > "$d.neg$n.log" 2>&1
  rules=$(grep -o 'DDR3 [A-Za-z_()0-9]* violated' "$d.neg$n.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
  if [ "$rules" = "$rule " ]; then
    echo "negative $label NEG=$n $rule: reported exactly $rules(device): $(grep -m1 'DDR3 VIOLATION' "$d.neg$n.log" | cut -c1-200)"
  else
    echo "negative $label NEG=$n $rule: WRONG rule set: '$rules' (see $d.neg$n.log)"; fail=1
  fi
}

if [ "${NEG_ONLY:-0}" != 1 ]; then
  for m in $MATRIX; do
    w=${m%%:*}; b=${m##*:}
    d=$S/x${w}_${b#DDR3-}
    if ! build "$d" "$w" "$b"; then echo "x$w $b: BUILD FAILED (see $d.build.log)"; fail=1; continue; fi
    run_pass "x$w $b" "$d"
    if [ "${LONG:-0}" = 1 ]; then
      run_pass "x$w $b REFPD=1" "$d" "+REFPD=1 +NTXN=400"
      run_pass "x$w $b REFPD=2" "$d" "+REFPD=2 +NTXN=400"
      run_long "x$w $b" "$d"
    fi
  done
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  w=${NEG_MODEL%%:*}; b=${NEG_MODEL##*:}
  d=$S/x${w}_${b#DDR3-}
  if build "$d" "$w" "$b"; then
    for r in $NEG_RULES; do n=${r%%:*}; rule=${r##*:}; run_neg "controller" "$d" "$n" "$rule"; done
  else echo "negative controller runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
# ADDENDA=1 (add-only, off by default): the same controller against the DDR3L (JESD79-3-1A.01, +DDR3_STANDARD=3L) and DDR3U (JESD79-3-2, 3U) timing
# sets of already built models: every run must PASS with VIOLATIONS: 0, and the controller's negative runs must still report exactly their rule.
if [ "${ADDENDA:-0}" = 1 ]; then
  ARUNS=${ADDENDA_RUNS:-"8:DDR3-1600K:3L 8:DDR3-1066F:3L 16:DDR3-1600K:3U 8:DDR3-800D:3U"}
  ANEG=${ADDENDA_NEG_RULES:-"1:tRCD 5:tFAW 10:tRFC 13:tXS 16:ODTH"}
  for e in $ARUNS; do
    w=${e%%:*}; r=${e#*:}; b=${r%%:*}; s=${r##*:}
    d=$S/x${w}_${b#DDR3-}
    if ! build "$d" "$w" "$b"; then echo "x$w $b $s: BUILD FAILED (see $d.build.log)"; fail=1; continue; fi
    run_pass "x$w $b standard $s" "$d" "+DDR3_STANDARD=$s"
  done
  w=${NEG_MODEL%%:*}; b=${NEG_MODEL##*:}
  d=$S/x${w}_${b#DDR3-}
  if build "$d" "$w" "$b"; then
    for s in 3L 3U; do
      for r in $ANEG; do n=${r%%:*}; rule=${r##*:}; run_neg "controller standard $s" "$d" "$n" "$rule" "+DDR3_STANDARD=$s"; done
    done
  else echo "addenda negative runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
exit $fail
