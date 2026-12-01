#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-DDR4 gate under Carcilator. For every (width, grade) of the matrix one model is built (tools/ddr4/build.sh) and run with the random-traffic
# controller followed by ALL directed feature tests (rtl/ddr4_ref_ctrl/ddr4_bfm_tests*.svh: write leveling, MPR read training, read preamble
# training, VrefDQ training, DM / write DBI / read DBI, write CRC with injected errors, CA parity with an injected error, ODT, CAL, PDA, MPSM,
# temperature controlled refresh, TDQS, sPPR, gear-down, DLL off, frequency change). Every run must print `DDR4: PASS (...)` and
# `DDR4 VIOLATIONS: 0`, and the errors the devices detected (CRC / parity: injected on purpose) must equal the number the tests injected.
# Then the extra configurations (two and four ranks, x4 components, the frequency-change operating points, the hand-typed timing mode) and the negative runs:
# one deliberate one-step violation per rule (+NEG=<n> of one already built model) must report exactly its rule.
# Usage: tools/ddr4/run_all.sh <scratch dir> [widths...] (default: 8 16)
# Env: GRADES (default "DDR4-1600K DDR4-2400R DDR4-3200AA"), NTXN (random transactions, default 3000), PD_EVERY, SR_EVERY, TESTS (hex mask of the
#      directed tests, default 7ffff = all), NEG_RULES, FEAT_NEG_RULES, NEG_ONLY=1, SKIP_NEG=1, SKIP_EXTRA=1, NEG_NTXN (default 3000: tRFC needs a
#      refresh), BL (0 BL8 | 1 OTF | 2 BC4, default 1), RUN_TIMEOUT (s, default 1500).
#      LONG=1: also a soak run of every (width, grade) model (+SEED=7 +NTXN=${LONG_NTXN:-100000}, the directed tests included, LONG_TIMEOUT s default 14400)
#      that must PASS with VIOLATIONS: 0 and detected == injected errors.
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
TESTS=${TESTS:-7ffff}
NEG_NTXN=${NEG_NTXN:-3000}
RUN_TIMEOUT=${RUN_TIMEOUT:-1500}
# negative runs of the random-traffic controller (+NEG=n of the x16 DDR4-2400R model) and of the feature tests (model, test mask)
NEG_RULES=${NEG_RULES:-"1:tRCD 2:tRP 3:tRAS 4:tRRD_L 5:tCCD_L 6:tWTR_L 7:tRFC 8:tFAW 9:tWR 10:tRTP"}
# (NEG 15, gear-down, needs DDR4-2666 or faster: its model is the x16 DDR4-3200AA one; the others use the x16 DDR4-2400R model)
FEAT_NEG_RULES=${FEAT_NEG_RULES:-"11:tWR_CRC_DM:80 12:tPAR_ALERT_RSP:100 13:ODTH:200 14:tMOD_tCAL:400 16:tXMP:1000 17:tPGM_Exit:8000"}
GEAR_NEG_RULES=${GEAR_NEG_RULES:-"15:tCMD_GEAR:10000"}
fail=0
COMMON=(-b "$BL" -G NTXN=$NTXN -G PD_EVERY=$PD_EVERY -G SR_EVERY=$SR_EVERY)

# build <dir> <width> <grade> [build.sh args]: idempotent (an existing obj/Vtb is reused)
build() {
  local d=$1; shift
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  timeout 3000 "$HERE/tools/ddr4/build.sh" "$1" "$2" "$d" "${COMMON[@]}" "${@:3}" > "$d.build.log" 2>&1
}

# run_pass <label> <dir> [test mask] [extra plusargs]: run the tests, check the PASS / VIOLATIONS / detected-vs-injected lines
run_pass() {
  local label=$1 d=$2 mask=${3:-$TESTS} pass viol det exp
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +TESTMASK=$mask ${4:-} > "$d.run.log" 2>&1
  pass=$(grep -m1 '^DDR4: PASS' "$d.run.log")
  viol=$(grep -m1 '^DDR4 VIOLATIONS:' "$d.run.log")
  det=$(grep -m1 '^DDR4 DEVICE-DETECTED:' "$d.run.log" | sed 's/^DDR4 DEVICE-DETECTED: //')
  exp=$(grep -m1 '^DDR4 BFM EXPECTED-DETECTIONS:' "$d.run.log" | sed 's/^DDR4 BFM EXPECTED-DETECTIONS: //')
  if [ -n "$pass" ] && [ "$viol" = "DDR4 VIOLATIONS: 0" ] && [ "$det" = "$exp" ]; then
    echo "$label: $pass; $viol; detected errors == injected ($det)"
  else
    echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line}; detected '$det' injected '$exp' (see $d.run.log)"; fail=1
  fi
}

# run_neg <label> <dir> <neg id> <rule> <test mask> <ntxn>
run_neg() {
  local label=$1 d=$2 n=$3 rule=$4 mask=$5 ntxn=$6 rules
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +TESTMASK=$mask +NEG=$n +NTXN=$ntxn > "$d.neg$n.log" 2>&1
  rules=$(grep -o 'DDR4 [A-Za-z_()0-9]* violated' "$d.neg$n.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
  if [ "$rules" = "$rule " ]; then
    echo "negative $label NEG=$n $rule: reported exactly $rules(device): $(grep -m1 'DDR4 VIOLATION' "$d.neg$n.log" | cut -c1-200)"
  else
    echo "negative $label NEG=$n $rule: WRONG rule set: '$rules' (see $d.neg$n.log)"; fail=1
  fi
}

if [ "${NEG_ONLY:-0}" != 1 ]; then
  for w in $WIDTHS; do for g in $GRADES; do
    d=$S/x${w}_${g#DDR4-}
    if ! build "$d" "$w" "$g"; then echo "x$w $g: BUILD FAILED (see $d.build.log)"; fail=1; continue; fi
    run_pass "x$w $g" "$d"
    if [ "${LONG:-0}" = 1 ]; then RUN_TIMEOUT=${LONG_TIMEOUT:-14400} run_pass "x$w $g long" "$d" "$TESTS" "+SEED=7 +NTXN=${LONG_NTXN:-100000}"; fi
  done; done
  if [ "${SKIP_EXTRA:-0}" != 1 ]; then
    # x4 components (16 x4 = 64 bits)
    d=$S/x4_2400R
    if build "$d" 4 DDR4-2400R; then run_pass "x4 DDR4-2400R" "$d"; else echo "x4 DDR4-2400R: BUILD FAILED (see $d.build.log)"; fail=1; fi
    # frequency change: DDR4-3200AA initialised at DDR4-2133 (938 ps), through self refresh to DDR4-3200 (625 ps)
    d=$S/x8_3200AA_freq
    if build "$d" 8 DDR4-3200AA -t 938 -t2 625; then run_pass "x8 DDR4-3200AA 2133->3200" "$d"; else echo "x8 freq: BUILD FAILED (see $d.build.log)"; fail=1; fi
    # devices built hot (Options::hot, 90 C from power-up: tREFI / 2): the temperature test refreshes at the hot rate (the 7.8 us refresh of the
    # random traffic would be too slow for them, so the run is short)
    d=$S/x8_2400R_hot
    if build "$d" 8 DDR4-2400R -G HOT=1; then run_pass "x8 DDR4-2400R hot devices" "$d" 2000 "+NTXN=300"; else echo "x8 hot: BUILD FAILED (see $d.build.log)"; fail=1; fi
    # ranks (build.sh -R): two and four ranks of components on one channel, CS_n and ODT per rank, per-rank mode registers (RTT_NOM, RTT_WR, a
    # different RTT_PARK per rank) and refresh, rank-to-rank turnaround; tb_ddr4.sv checks the shared bus (RANK_BUS) and every rank's termination
    # (RANK_ODT); the directed feature tests run on rank 0 only, so these runs are the random traffic with refresh / power-down / self refresh
    d=$S/x8_1600K_r2
    if build "$d" 8 DDR4-1600K -R 2; then run_pass "x8 DDR4-1600K 2 ranks" "$d" 0 "+NTXN=3000"; else echo "x8 2 ranks: BUILD FAILED (see $d.build.log)"; fail=1; fi
    d=$S/x8_2400R_r4
    if build "$d" 8 DDR4-2400R -R 4; then run_pass "x8 DDR4-2400R 4 ranks" "$d" 0 "+NTXN=3000"; else echo "x8 4 ranks: BUILD FAILED (see $d.build.log)"; fail=1; fi
    # the controller with timing values typed in by hand from the spec for DDR4-2400R x8
    d=$S/x8_2400R_hand
    if build "$d" 8 DDR4-2400R -H "$HERE/tools/ddr4/hand_DDR4-2400R_x8.svh"; then
      cat "$d/hand.txt" 2>/dev/null | sed 's/^/  /'
      run_pass "x8 DDR4-2400R hand-typed timings" "$d"
    else echo "x8 hand: BUILD FAILED (see $d.build.log)"; fail=1; fi
  fi
fi
# SEED_REGRESS=1: the controller restarted its refresh debt at 0 after every self refresh while the die's debt (JESD79-4C 4.26) stands still in self refresh and is not
# cleared by it, so the die's debt ratcheted up by ~0.85 x tREFI per self refresh round and reported tREFI(postpone) after ~10 rounds (+SEED=7, 15000 transactions,
# traffic only). Single rank and two ranks must PASS with VIOLATIONS: 0.
if [ "${SEED_REGRESS:-0}" = 1 ]; then
  d=$S/x16_1600K
  if build "$d" 16 DDR4-1600K; then run_pass "x16 DDR4-1600K refresh debt regression" "$d" 0 "+SEED=7 +NTXN=15000"; else echo "refresh debt regression: BUILD FAILED (see $d.build.log)"; fail=1; fi
  d=$S/x8_1600K_r2
  if build "$d" 8 DDR4-1600K -R 2; then run_pass "x8 DDR4-1600K 2 ranks refresh debt regression" "$d" 0 "+SEED=7 +NTXN=15000"; else echo "2-rank refresh debt regression: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  d=$S/x16_2400R
  if build "$d" 16 DDR4-2400R; then
    for r in $NEG_RULES; do n=${r%%:*}; rule=${r##*:}; run_neg "controller" "$d" "$n" "$rule" 0 "$NEG_NTXN"; done
  else echo "negative controller runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
  d=$S/x16_2400R
  for r in $FEAT_NEG_RULES; do
    n=${r%%:*}; rest=${r#*:}; rule=${rest%%:*}; mask=${rest##*:}
    run_neg "feature" "$d" "$n" "$rule" "$mask" 0
  done
  # rank negatives: one clock too little between the commands of two ranks (18 RD->RD, 19 WR->RD: DDR4-1600 has CL - CWL < 5) and no termination
  # of the other rank (21): the bus / ODT monitors must name exactly that rule
  d=$S/x8_1600K_r2
  if [ -x "$d/obj/Vtb" ] || build "$d" 8 DDR4-1600K -R 2; then
    for r in 18:RANK_BUS 19:RANK_BUS 21:RANK_ODT; do n=${r%%:*}; rule=${r##*:}; run_neg "rank" "$d" "$n" "$rule" 0 3000; done
  else echo "rank negative runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
  d=$S/x16_3200AA
  if build "$d" 16 DDR4-3200AA; then
    for r in $GEAR_NEG_RULES; do
      n=${r%%:*}; rest=${r#*:}; rule=${rest%%:*}; mask=${rest##*:}
      run_neg "feature" "$d" "$n" "$rule" "$mask" 0
    done
  else echo "negative gear-down run: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
exit $fail
