#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-GDDR6 gate under Carcilator. For every grade one model is built (tools/gddr6/build.sh); all modes and negative runs are RUN TIME plusargs of that
# one model (no rebuild per mode or per negative).
#  1. Positive runs of the random traffic + directed scenarios (rtl/gddr6_ref_ctrl/tb_gddr6.sv), every grade: `GDDR6: PASS (...)` and `GDDR6 VIOLATIONS: 0`
#     (writes and reads compared beat by beat, the EDC of every burst compared with the CRC computed by the testbench).
#  2. Mode runs at every grade built, same two lines: x8 (+X8=1), pseudo-channel (+PC=1), WCK QDR (+QDR=1), and all three together (the controls and the
#     negative runs stay on MODE_GRADE, default G16).
#  3. Control runs (the strap / mode register the device sees differs from the mode the testbench drives): they must NOT pass cleanly, which shows the mode
#     runs really exercise the mode (x8: undriven lane / data wrong; pseudo-channel: CE = L in two channel mode reported as CE(2ch); QDR: MR10 OP9 set on a DDR-rate
#     WCK fails the WCK2CK training and tWCK2CKSYNC; QDR-rate WCK with MR10 OP9 = 0 is reported as tWCK(ratio)).
#  4. Negative runs on MODE_GRADE: one deliberate one-clock violation per controller rule (+NEG=<n>) must report exactly that rule and no other.
#  5. Rules that cannot be isolated by a one-clock-early controller command, checked here so that the statement stays true:
#     tRC: tRAS + tRP >= tRC at every grade built (tRC = 44 ns = 32 ns + 12 ns, rounding up each part can only enlarge the sum; an ACTIVATE one clock before
#     tRC is also before the end of tRP).
# Usage: tools/gddr6/run_all.sh <scratch dir>
# Env: GRADES (default "G12 G14 G16 G18 G20"), DENS (default 16), NTXN (default 400), NEG_RULES, MODES, CONTROLS, RUN_TIMEOUT (s, default 900)
#      LONG=1: also a soak run of every grade (+SEED=7 +NTXN=${LONG_NTXN:-50000}, LONG_TIMEOUT s default 14400) that must PASS with VIOLATIONS: 0.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
GRADES=${GRADES:-"G12 G14 G16 G18 G20"}
DENS=${DENS:-16}
NTXN=${NTXN:-400}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
NEG_NTXN=${NEG_NTXN:-30}
# n:rule (the rule name the device prints in GDDR6 RULE-COUNT); 1..8 violate on every random transaction, 9.. once at one place of the directed scenarios
NEG_RULES=${NEG_RULES:-"1:tRCDRD 2:tRCDWR 3:tRAS 4:tRP 5:tWR 6:tRTP 7:tRFC 8:WCK2CK(trained)
 9:tRRDS 10:tRRDL 11:tFAW 12:tPPD 13:tCCD 14:tCCD 15:tWTR 16:tWTR 17:tMRD 18:tMOD 19:tKO 20:tRREFD 21:tCCDMW 22:tACTPDE 23:tPREPDE 24:tCPDED 25:tXP 26:tXS 27:tREFPDE 28:tREFPDE 29:tRP"}
# name:plusargs
MODES=${MODES:-"x8:+X8=1 pseudo-channel:+PC=1 wck-qdr:+QDR=1 x8+pc+qdr:+X8=1,+PC=1,+QDR=1"}
CONTROLS=${CONTROLS:-"x8-strap-high:+X8=1,+STRAP_X8=0 pc-strap-high:+PC=1,+STRAP_PC=0 qdr-mr-on-ddr-wck:+MR_QDR=1 qdr-wck-on-ddr-mr:+QDR=1,+MR_QDR=0"}
MODE_GRADE=${MODE_GRADE:-G16}
fail=0
run() { # <logfile> <plusargs comma separated>
  local log=$1; shift
  # shellcheck disable=SC2086
  timeout "$RUN_TIMEOUT" taskset -c 1-15,17-31 "$d/obj/Vtb" $(echo "$1" | tr ',' ' ') > "$log" 2>&1
}
for g in $GRADES; do
  d="$S/$g"
  if [ ! -x "$d/obj/Vtb" ]; then
    mkdir -p "$d"
    timeout 3000 "$HERE/tools/gddr6/build.sh" "$DENS" "$g" "$d" -G NTXN=$NTXN > "$d.build.log" 2>&1 || { echo "$g: BUILD FAILED (see $d.build.log)"; fail=1; continue; }
  fi
  run "$d.run.log" ""
  pass=$(grep -m1 '^GDDR6: PASS' "$d.run.log")
  viol=$(grep -m1 '^GDDR6 VIOLATIONS:' "$d.run.log")
  if [ -n "$pass" ] && [ "$viol" = "GDDR6 VIOLATIONS: 0" ]; then echo "$g: $pass; $viol"; else echo "$g: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fail=1; fi
  # the x8 / pseudo-channel / QDR modes (and all three together) at every grade built (run time plusargs of the model just run)
  for m in $MODES; do
    name=${m%%:*}; args=${m#*:}
    run "$d.mode-$name.log" "$args"
    pass=$(grep -m1 '^GDDR6: PASS' "$d.mode-$name.log")
    viol=$(grep -m1 '^GDDR6 VIOLATIONS:' "$d.mode-$name.log")
    if [ -n "$pass" ] && [ "$viol" = "GDDR6 VIOLATIONS: 0" ]; then echo "MODE $name ($g): $pass; $viol"; else echo "MODE $name ($g): FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.mode-$name.log)"; fail=1; fi
  done
  if [ "${LONG:-0}" = 1 ]; then
    RUN_TIMEOUT=${LONG_TIMEOUT:-14400} run "$d.long.log" "+SEED=7,+NTXN=${LONG_NTXN:-50000}"
    pass=$(grep -m1 '^GDDR6: PASS' "$d.long.log"); viol=$(grep -m1 '^GDDR6 VIOLATIONS:' "$d.long.log")
    if [ -n "$pass" ] && [ "$viol" = "GDDR6 VIOLATIONS: 0" ]; then echo "$g long: $pass; $viol"; else echo "$g long: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.long.log)"; fail=1; fi
  fi
done
# SEED_REGRESS=1: the watchdog of tb_gddr6.sv computed MAXCYC * TCK in 32 bits (overflow: it fired at 790 us on G12 although the run was healthy); a G12 run that
# lasts past 790 us (+NTXN=15000, ~850 us) must PASS.
if [ "${SEED_REGRESS:-0}" = 1 ]; then
  d="$S/G12"
  if [ -x "$d/obj/Vtb" ]; then
    run "$d.regress.log" "+NTXN=15000"
    pass=$(grep -m1 '^GDDR6: PASS' "$d.regress.log"); viol=$(grep -m1 '^GDDR6 VIOLATIONS:' "$d.regress.log")
    if [ -n "$pass" ] && [ "$viol" = "GDDR6 VIOLATIONS: 0" ]; then echo "G12 watchdog regression (+NTXN=15000): $pass; $viol"; else echo "G12 watchdog regression: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.regress.log)"; fail=1; fi
  fi
fi
g1=$MODE_GRADE
d="$S/$g1"
if [ ! -x "$d/obj/Vtb" ]; then
  mkdir -p "$d"
  timeout 3000 "$HERE/tools/gddr6/build.sh" "$DENS" "$g1" "$d" -G NTXN=$NTXN > "$d.build.log" 2>&1 || { echo "$g1: BUILD FAILED (see $d.build.log)"; fail=1; }
fi
if [ -x "$d/obj/Vtb" ]; then
  for c in $CONTROLS; do
    name=${c%%:*}; args=${c#*:}
    run "$d.control-$name.log" "$args"
    pass=$(grep -m1 '^GDDR6: PASS' "$d.control-$name.log")
    viol=$(grep -m1 '^GDDR6 VIOLATIONS:' "$d.control-$name.log")
    if [ "$name" = qdr-wck-on-ddr-mr ] && ! grep -q 'RULE-COUNT.*tWCK(ratio)' "$d.control-$name.log"; then echo "CONTROL $name ($g1): FAILED, tWCK(ratio) not reported (see $d.control-$name.log)"; fail=1
    elif [ -z "$pass" ] || [ "$viol" != "GDDR6 VIOLATIONS: 0" ]; then echo "CONTROL $name ($g1): detected as intended (${pass:-no PASS}; ${viol:-no VIOLATIONS line})"; else echo "CONTROL $name ($g1): FAILED, a wrong strap passed cleanly (see $d.control-$name.log)"; fail=1; fi
  done
  for nr in $NEG_RULES; do
    n=${nr%%:*}; rule=${nr#*:}
    extra=""; [ "$n" -ge 9 ] && extra="+NTXN=$NEG_NTXN"
    run "$d.neg$n.log" "+NEG=$n $extra"
    rules=$(grep '^GDDR6 RULE-COUNT' "$d.neg$n.log" | sed 's/.*\] //; s/: [0-9]*$//' | sort -u)
    done_line=$(grep -c '^GDDR6: DONE' "$d.neg$n.log")
    tbfail=$(grep -c 'GDDR6: FAIL' "$d.neg$n.log")
    if [ "$rules" = "$rule" ] && [ "$done_line" = 1 ] && [ "$tbfail" = 0 ]; then echo "NEG $n: caught by exactly $rule"; else echo "NEG $n: FAILED expected only '$rule', got '$(echo $rules | tr '\n' ' ')' (done $done_line, tb failures $tbfail; see $d.neg$n.log)"; fail=1; fi
  done
  # rules that cannot be isolated
  for g in $GRADES; do
    p="$S/$g/gddr6_params.svh"
    [ -f "$p" ] || continue
    trc=$(sed -n 's/.*P_TRC = \([0-9]*\);/\1/p' "$p"); tras=$(sed -n 's/.*P_TRAS = \([0-9]*\);/\1/p' "$p"); trp=$(sed -n 's/.*P_TRP = \([0-9]*\);/\1/p' "$p")
    if [ "$((tras + trp))" -ge "$trc" ]; then echo "NEG tRC ($g): not isolatable, tRAS + tRP = $((tras + trp)) >= tRC = $trc"; else echo "NEG tRC ($g): FAILED tRAS + tRP = $((tras + trp)) < tRC = $trc: add a +NEG run"; fail=1; fi
  done
fi
[ $fail = 0 ] && echo "E2E-GDDR6: ALL PASS" || { echo "E2E-GDDR6: FAILURES"; exit 1; }
