#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-DDR5 gate under Carcilator. For every (width, grade, bin) of the matrix one model is built (tools/ddr5/build.sh) and run with the
# random-traffic controller (refresh, power-down, self refresh) followed by the directed tests (write leveling, CA / CS training, read
# training pattern, read preamble training, write CRC with injected errors, DM, BC8, BL32 on x4, ZQ). Every run must print
# `DDR5: PASS (...)` and `DDR5 VIOLATIONS: 0`, and the CRC errors the device detected must equal the number the testbench injected.
# Extra runs per model: ECC error injection with manual ECS, non-target ODT; of the first x8 model: FGR with REFab and with REFsb. Then the negative runs: one deliberate one-step violation per
# controller rule (+NEG=<id>): the run must print `DDR5 NEG-FIRED`, the device must report the rule of the id (and only rules
# from its documented shadow set) and must NOT print `DDR5 VIOLATIONS: 0`. A bogus id (+NEG=99) must fail the gate (the gate can fail).
# Usage: tools/ddr5/run_all.sh <scratch dir> [configs...]  (a config is <width>:<grade><bin>, e.g. 8:4800B)
# Env: CONFIGS (default "4:4800B 8:3200A 8:4800B 8:6400C 16:4800B 16:5600B"), NTXN (default 1500), NEG_NTXN (default 1500), RUN_TIMEOUT (s),
#      SKIP_NEG=1, NEG_ONLY=1, NEG_CONFIG (default 8:4800B; the x16 config adds the 2K-page tFAW run), NEG_IDS.
#      LONG=1: also a soak run of every config (+SEED=7 +NTXN=${LONG_NTXN:-100000}, power-down / self refresh cadence of the gate, LONG_TIMEOUT s default 14400)
#      that must PASS with VIOLATIONS: 0 and detected == injected CRC errors.

# neg_primary <id> <width> <table primary>: the rule a negative run must be caught by on this width. Only id 33 depends on the
# width: JESD79-5 Table 342 gives the hPPR programming time as tPGMa = 1000 ms for x4/x8 and tPGMb = 2000 ms for x16, so the
# hPPR programming-time miss of an x16 part is (exactly) tPGMb, never tPGMa (the controller waits P_TPGM_PS of the same width).
neg_primary() { if [ "$1" = 33 ] && [ "$2" = 16 ]; then echo tPGMb; else echo "$3"; fi; }
# RUN_ALL_LIB=1 (sourced by the unit test crates/ddr5-carc/tests/gate_neg_rules.rs): definitions only
[ "${RUN_ALL_LIB:-0}" = 1 ] && return 0

set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
CONFIGS=${*:-${CONFIGS:-"4:4800B 8:3200A 8:4800B 8:6400C 16:4800B 16:5600B"}}
NTXN=${NTXN:-1500}
NEG_NTXN=${NEG_NTXN:-1500}
RUN_TIMEOUT=${RUN_TIMEOUT:-1800}
NEG_CONFIG=${NEG_CONFIG:-8:4800B}
fail=0

# id : primary rule : allowed extra rules (documented shadowing) : plusargs for the run
# (tRC = tRAS + tRP and tFAW_1K = 4 x tRRD_S at every grade: the tRP / tFAW misses also miss tRC / tRRD_S)
NEG_TABLE=${NEG_TABLE:-"
1:tRCD::
2:tRP:tRC:
3:tRAS::
4:tRRD_L::
5:tRRD_S:tFAW:
6:tCCD_L::
7:tCCD_S::
8:tWTR_L::
9:tWTR_S::
11:tWR::
12:tRTP::
13:tRFC1::
14:tRTW::
15:tCCD_L_WR2:tCCD_L_WR:
16:tXS::+SR_EVERY=40
17:tXS_DLL::+SR_EVERY=40
18:tXP::+PD_EVERY=40
19:tPD::+PD_EVERY=40
20:tZQCAL::+NTXN=20 +TESTMASK=200
21:tZQLAT::+NTXN=20 +TESTMASK=200
23:tCSL::+SR_EVERY=40
13:tRFC2::+FGR=1
24:tREFSBRD::+FGR=2
30:tMPSMX::+NTXN=0 +TESTMASK=400
31:RAAMMT::+NTXN=0 +TESTMASK=800
32:tRFM::+NTXN=0 +TESTMASK=800
33:tPGMa::+NTXN=0 +TESTMASK=2000
34:tPGM_sPPR::+NTXN=0 +TESTMASK=2000
35:tPGM_Exit::+NTXN=0 +TESTMASK=2000
36:tPGMPST::+NTXN=0 +TESTMASK=2000
37:tPGMPST_sPPR::+NTXN=0 +TESTMASK=2000
38:PPR(guardkey)::+NTXN=0 +TESTMASK=2000
39:MR(ODTL)::+NTXN=0 +TESTMASK=4000
40:ECS(modechange)::+NTXN=0 +TESTMASK=1000
41:tECSc::+NTXN=0 +TESTMASK=1000
"}

build() {
  local d=$1; shift
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  timeout 3000 "$HERE/tools/ddr5/build.sh" "$@" "$d" > "$d.build.log" 2>&1
}

cfg_dir() { echo "$S/x${1%%:*}_${1##*:}"; }

build_cfg() {
  local c=$1 w g b d
  w=${c%%:*}; g=${c##*:}; b=${g: -1}; g=${g%?}
  d=$(cfg_dir "$c")
  mkdir -p "$d"
  if ! build "$d" "$w" "$g" "$b"; then echo "$c: BUILD FAILED (see $d.build.log)"; fail=1; return 1; fi
}

run_pass() {
  local label=$1 d=$2 args=$3 pass viol det exp
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" $args > "$d.run.log" 2>&1
  pass=$(grep -m1 '^DDR5: PASS' "$d.run.log")
  viol=$(grep -m1 '^DDR5 VIOLATIONS:' "$d.run.log")
  det=$(grep -m1 '^DDR5 DEVICE-DETECTED:' "$d.run.log" | sed 's/^DDR5 DEVICE-DETECTED: //')
  exp=$(grep -m1 '^DDR5 BFM EXPECTED-DETECTIONS:' "$d.run.log" | sed 's/^DDR5 BFM EXPECTED-DETECTIONS: //')
  if [ -n "$pass" ] && [ "$viol" = "DDR5 VIOLATIONS: 0" ] && [ "$det" = "$exp" ] && [ -n "$det" ]; then
    echo "$label: $pass; $viol; detected errors == injected ($det)"
  else
    echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line}; detected '$det' injected '$exp' (see $d.run.log)"; fail=1
  fi
}

# run_neg <label> <dir> <id> <primary> <allowed> <extra plusargs>
run_neg() {
  local label=$1 d=$2 id=$3 prim=$4 allowed=$5 extra=$6 fired rules ok r
  local tag; tag=$(echo "$extra" | tr -c 'A-Za-z0-9\n' _)
  local base="+NEG=$id +NTXN=$NEG_NTXN +TESTMASK=0"
  case "$extra" in *NTXN*) base="+NEG=$id" ;; esac
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" $base $extra > "$d.neg$id$tag.log" 2>&1
  fired=$(grep -c '^DDR5 NEG-FIRED' "$d.neg$id$tag.log")
  rules=$(grep '^DDR5 RULE-COUNT' "$d.neg$id$tag.log" | sed 's/^DDR5 RULE-COUNT \[[^]]*\] \(.*\): [0-9]*$/\1/' | sort -u | tr '\n' ' ')
  ok=1
  [ "$fired" -ge 1 ] || ok=0
  echo " $rules" | grep -q " $prim " || ok=0
  for r in $rules; do
    if [ "$r" != "$prim" ] && ! echo ",$allowed," | grep -q ",$r,"; then ok=0; fi
  done
  if [ $ok = 1 ]; then echo "$label: NEG $id ($prim$extra) caught by exactly its rule: [${rules% }]"; else echo "$label: NEG $id ($prim$extra) FAILED: fired=$fired rules=[${rules% }] (see $d.neg$id$tag.log)"; fail=1; fi
}

if [ "${NEG_ONLY:-0}" != 1 ]; then
  for c in $CONFIGS; do
    build_cfg "$c" || continue
    d=$(cfg_dir "$c")
    run_pass "$c" "$d" "+NTXN=$NTXN +PD_EVERY=250 +SR_EVERY=400"
    # on-die ECC: 64 code words of row 1 / bank 0 corrupted in the array (+DDR5_ECC_FLIP), manual ECS must count them (MR16-MR20)
    run_pass "$c ECC injection" "$d" "+NTXN=300 +TESTMASK=1000 +ECS_ERRS=64 +DDR5_ECC_FLIP=0:1:0:64"
    # non-target ODT commands (the device decodes them only with +DDR5_NT_ODT) and the termination latencies
    run_pass "$c ODT NT" "$d" "+NTXN=0 +TESTMASK=4000 +DDR5_NT_ODT"
    if [ "${LONG:-0}" = 1 ]; then RUN_TIMEOUT=${LONG_TIMEOUT:-14400} run_pass "$c long" "$d" "+SEED=7 +NTXN=${LONG_NTXN:-100000} +PD_EVERY=250 +SR_EVERY=400"; fi
  done
  # FGR runs of the first model of the matrix that is x8 (REFab FGR and REFsb)
  for c in $CONFIGS; do
    case "$c" in 8:*)
      d=$(cfg_dir "$c")
      [ -x "$d/obj/Vtb" ] && {
        run_pass "$c FGR REFab" "$d" "+NTXN=$NTXN +FGR=1 +PD_EVERY=250 +SR_EVERY=400"
        run_pass "$c FGR REFsb" "$d" "+NTXN=$NTXN +FGR=2 +PD_EVERY=250 +SR_EVERY=400"
      }
      break ;;
    esac
  done
fi

if [ "${SKIP_NEG:-0}" != 1 ]; then
  build_cfg "$NEG_CONFIG" && {
    d=$(cfg_dir "$NEG_CONFIG")
    while IFS=: read -r id prim allowed extra; do
      [ -z "$id" ] && continue
      case " ${NEG_IDS:-$id} " in *" $id "*) run_neg "$NEG_CONFIG" "$d" "$id" "$(neg_primary "$id" "${NEG_CONFIG%%:*}" "$prim")" "$allowed" "$extra" ;; esac
    done <<< "$NEG_TABLE"
    # the gate must be able to fail: a bogus id never fires
    run_neg_bogus() {
      timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG=99 +NTXN=200 +TESTMASK=0 > "$d.neg99.log" 2>&1
      if grep -q '^DDR5 NEG-FIRED' "$d.neg99.log"; then echo "bogus NEG 99 FIRED: the gate cannot fail"; fail=1; else echo "bogus NEG 99: no NEG-FIRED line, the gate rejects it (as intended)"; fi
    }
    run_neg_bogus
  }
  # x16 (2K page) tFAW and x4 tCCD_L_WR runs
  for c in 16:4800B 4:4800B; do
    case " $CONFIGS " in *" $c "*) ;; *) continue ;; esac
    d=$(cfg_dir "$c"); [ -x "$d/obj/Vtb" ] || continue
    if [ "${c%%:*}" = 16 ]; then run_neg "$c" "$d" 10 tFAW "" ""; else run_neg "$c" "$d" 15 tCCD_L_WR "" ""; fi
  done
fi
[ $fail = 0 ] && echo "E2E-DDR5: ALL PASS" || echo "E2E-DDR5: FAILURES"
exit $fail
