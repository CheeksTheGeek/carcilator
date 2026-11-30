#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-GDDR6 gate under Carcilator. For every grade one model is built (tools/gddr6/build.sh); all modes and negative runs are RUN TIME plusargs of that
# one model (no rebuild per mode or per negative).
#  1. Positive runs of the random traffic + directed scenarios (rtl/gddr6_ref_ctrl/tb_gddr6.sv), every grade: `GDDR6: PASS (...)` and `GDDR6 VIOLATIONS: 0`
#     (writes and reads compared beat by beat, the EDC of every burst compared with the CRC computed by the testbench).
#  2. Mode runs on the first grade, same two lines: x8 (+X8=1), pseudo-channel (+PC=1), WCK QDR (+QDR=1), and all three together.
#  3. Control runs (the strap the device sees differs from the mode the testbench drives): they must NOT pass cleanly, which shows the mode runs
#     really exercise the strap (x8: undriven lane / data wrong; pseudo-channel: CE = L in two channel mode reported as CE(2ch)).
#  4. Negative runs on the first grade: one deliberate one-clock violation per controller rule (+NEG=<n>) must report exactly that rule and no other.
#  5. Rules that cannot be isolated by a one-clock-early controller command, checked here so that the statement stays true:
#     tRC: tRAS + tRP >= tRC at every grade built (an ACTIVATE one clock before tRC is also before the end of tRP);
#     tREFPDE (NEG 27, probe): a PDE tREFPDE - 1 after REFab is inside tKO and tRFC, which the model reports as well (suspected model bug, see the
#     report of the E2E work): the run is informational, a changed result is printed as NOTE.
# Known suspected model issues (not fixed here, the model is outside this gate): after an auto precharge completes the model keeps `Bank.open` (exec.rs rd / wr
# set ap_at, nothing ever clears open) so REFab / MRS / SRE / WCK2CK training then report STATE and tRAS(max) can fire; the testbench issues a PRECHARGE (a NOP
# for an idle bank) after every auto precharge for that reason. PDE / SRE after REFab inside tKO / tRFC are reported although they are NOP encodings.
# Usage: tools/gddr6/run_all.sh <scratch dir>
# Env: GRADES (default "G12 G14 G16 G18 G20"), DENS (default 16), NTXN (default 400), NEG_RULES, MODES, CONTROLS, RUN_TIMEOUT (s, default 900)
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
 9:tRRDS 10:tRRDL 11:tFAW 12:tPPD 13:tCCD 14:tCCD 15:tWTR 16:tWTR 17:tMRD 18:tMOD 19:tKO 20:tRREFD 21:tCCDMW 22:tACTPDE 23:tPREPDE 24:tCPDED 25:tXP 26:tXS"}
# name:plusargs
MODES=${MODES:-"x8:+X8=1 pseudo-channel:+PC=1 wck-qdr:+QDR=1 x8+pc+qdr:+X8=1,+PC=1,+QDR=1"}
CONTROLS=${CONTROLS:-"x8-strap-high:+X8=1,+STRAP_X8=0 pc-strap-high:+PC=1,+STRAP_PC=0"}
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
done
g1=$(echo $GRADES | awk '{print $1}')
d="$S/$g1"
if [ -x "$d/obj/Vtb" ]; then
  for m in $MODES; do
    name=${m%%:*}; args=${m#*:}
    run "$d.mode-$name.log" "$args"
    pass=$(grep -m1 '^GDDR6: PASS' "$d.mode-$name.log")
    viol=$(grep -m1 '^GDDR6 VIOLATIONS:' "$d.mode-$name.log")
    if [ -n "$pass" ] && [ "$viol" = "GDDR6 VIOLATIONS: 0" ]; then echo "MODE $name ($g1): $pass; $viol"; else echo "MODE $name ($g1): FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.mode-$name.log)"; fail=1; fi
  done
  for c in $CONTROLS; do
    name=${c%%:*}; args=${c#*:}
    run "$d.control-$name.log" "$args"
    pass=$(grep -m1 '^GDDR6: PASS' "$d.control-$name.log")
    viol=$(grep -m1 '^GDDR6 VIOLATIONS:' "$d.control-$name.log")
    if [ -z "$pass" ] || [ "$viol" != "GDDR6 VIOLATIONS: 0" ]; then echo "CONTROL $name ($g1): detected as intended (${pass:-no PASS}; ${viol:-no VIOLATIONS line})"; else echo "CONTROL $name ($g1): FAILED, a wrong strap passed cleanly (see $d.control-$name.log)"; fail=1; fi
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
  run "$d.neg27.log" "+NEG=27 +NTXN=$NEG_NTXN"
  rules=$(grep '^GDDR6 RULE-COUNT' "$d.neg27.log" | sed 's/.*\] //; s/: [0-9]*$//' | sort -u | tr '\n' ' ')
  if [ "$rules" = "tKO tREFPDE tRFC " ]; then echo "PROBE tREFPDE: PDE one clock early reports tKO, tREFPDE and tRFC (not isolatable; suspected model bug)"; else echo "NOTE PROBE tREFPDE changed: reports '$rules' (see $d.neg27.log)"; fi
fi
[ $fail = 0 ] && echo "E2E-GDDR6: ALL PASS" || { echo "E2E-GDDR6: FAILURES"; exit 1; }
