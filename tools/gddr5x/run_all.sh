#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-GDDR5X gate under Carcilator. For every configuration (width, MF, density, speed bin) one model is built (tools/gddr5x/build.sh); modes and negative runs
# are RUN TIME plusargs of that model (no rebuild per mode or per negative).
#  1. Positive runs of the random traffic + directed scenarios (rtl/gddr5x_ref_ctrl/tb_gddr5x.sv) on every configuration, plain and with +DBI=1 +BG=1:
#     `GDDR5X: PASS (...)` and `GDDR5X VIOLATIONS: 0` (every read and every EDC compared beat by beat with the testbench's own CRC-8).
#  2. Mode runs on MODE_CONFIG: DBI, ABI off, bank groups, all together.
#  3. Control runs (what the device sees differs from what the testbench drives): they must NOT pass cleanly, which shows the mode runs really exercise the
#     mode (x16 strap on an x32 part, MF pin flipped, ABI / DBI off in the mode register while the testbench uses them).
#  4. Negative runs on MODE_CONFIG: one deliberate one-clock violation per controller rule (+NEG=<n>); the run must report exactly that rule and no other,
#     finish (`GDDR5X: DONE`, a timeout is a failure) and have no testbench failure. A bogus negative (wrong rule for the id, an id that injects nothing) must be
#     REJECTED by the same check: the gate proves it can fail.
#  4b. The QDR operating mode (+QDR=1: MR8 A9 = 1 with the PLL/DLL on, the quarter-phase WCK, BL16 at tCK / 8, the QDR masks of Tables 24 - 26, training with 16
#     burst positions, CRC step 1, the DQ read preamble with +PRE=1): positive runs on EVERY configuration (plain, and +DBI=1 +BG=1 +PRE=1), mode runs, every
#     one-step negative of item 4 again in QDR mode, the QDR / DDR negatives 36 - 44, and two control runs that must fail with a DATA signature (the testbench drives
#     QDR with MR8 A9 clear, and DDR with MR8 A9 set).
#  5. Rules that cannot be isolated by a one-clock-early controller command, checked here so that the statement stays true: tRC (tRAS + tRP >= tRC at every
#     configuration built), tCKE and tPD (the same number of clocks at every configuration: one clock early trips both).
# Usage: tools/gddr5x/run_all.sh <scratch dir>
# Env: CONFIGS ("name:width:mf:density idx (0..4 = 4, 6, 8, 12, 16 Gb):grade idx ..."), NTXN (default 300), RUN_TIMEOUT (s, default 900), MODE_CONFIG (default x32q12)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
CONFIGS=${CONFIGS:-"x32q10:32:0:0:0 x32q11:32:0:1:1 x32q12:32:0:2:2 x32q13:32:0:3:3 x32q14:32:0:4:4 x16m0q12:16:0:2:2 x16m1q12:16:1:2:2 x16m1q14:16:1:3:4"}
MODE_CONFIG=${MODE_CONFIG:-x32q12}
NTXN=${NTXN:-300}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
# n:rule (the rule name the device prints in GDDR5X RULE-COUNT) [:plusargs]; 1..8 violate on every random transaction, 9.. once at one place of the directed scenarios
NEG_RULES=${NEG_RULES:-"1:tRCDRD|2:tRCDWR|3:tRAS|4:tRP|5:tWR|6:tRTPS|7:tRFC|8:WCK2CK(untrained)|9:tRRDS|10:tFAW|11:tCCDS|12:tRRDL:+BG=1|13:tCCDL:+BG=1|14:tWTRS|15:tWTRL:+BG=1|16:tPPD|17:tMRD|18:tRREFD|19:tRFCPB|20:tXP|21:tCPDED|22:tCKSRE|23:tCKSRX|24:tXS|25:tLTLTR|26:tLTRTR|27:tWTRTR|28:state(ACT to open bank)|29:state(RD/WR to closed bank)|30:state(REF with open bank)|31:state(MRS with open bank)|32:tREFI(postpone)|33:tXHP:+HIB=1|34:tXSH:+HIB=1|35:tINIT3"}
MODES=${MODES:-"hibernate:+HIB=1 dbi:+DBI=1 abi-off:+ABI=0 bank-groups:+BG=1 dbi+abi-off+bg:+DBI=1,+ABI=0,+BG=1 qdr:+QDR=1 qdr-hibernate:+QDR=1,+HIB=1 qdr-dbi+abi-off+bg+preamble:+QDR=1,+DBI=1,+ABI=0,+BG=1,+PRE=1"}
CONTROLS=${CONTROLS:-"x16-strap-on-x32:+STRAP=0 mf-pin-flipped:+MFPIN=1 abi-off-in-mr:+MRABI=0 dbi-off-in-mr:+DBI=1,+MRDBI=0 qdr-wck-with-mr8-a9-clear:+QDR=1,+MRQDR=0 ddr-wck-with-mr8-a9-set:+QDR=0,+MRQDR=1"}
# the controls that must fail with a DATA signature (testbench read / EDC mismatches: `GDDR5X: FAIL (mismatch N ...`), not with a rule that merely happens to trip
CONTROL_DATA=${CONTROL_DATA:-"qdr-wck-with-mr8-a9-clear ddr-wck-with-mr8-a9-set"}
QNEG_EXTRA=${QNEG_EXTRA:-"36:tWCKQ|37:QDR(PLL/DLL off)|38:DM(LDM = UDM = 1)|39:WCK(quarter phase)|40:QDR(RDQS mode)|42:LDFF(burst positions)|43:WRTR/RDTR(count)|44:LDFF/RDTR(count)"}
DNEG_EXTRA=${DNEG_EXTRA:-"41:DQ preamble(DDR)|42:LDFF(burst positions)|43:WRTR/RDTR(count)|44:LDFF/RDTR(count)"}
fail=0
d=""
run() { # <logfile> <plusargs comma separated>  (a timeout is a failure: the caller sees rc 124)
  local log=$1; shift
  # shellcheck disable=SC2086
  timeout "$RUN_TIMEOUT" taskset -c 1-15,17-31 "$d/obj/Vtb" $(echo "$1" | tr ',' ' ') > "$log" 2>&1
  return $?
}
build() { # <name> <w> <mf> <dens> <grade>
  local n=$1
  d="$S/$n"
  if [ ! -x "$d/obj/Vtb" ]; then
    mkdir -p "$d"
    timeout 3000 "$HERE/tools/gddr5x/build.sh" "$2" "$3" "$4" "$5" "$d" -G NTXN=$NTXN > "$d.build.log" 2>&1 || { echo "$n: BUILD FAILED (see $d.build.log)"; return 1; }
  fi
}
pos() { # <label> <logfile> <plusargs>
  run "$2" "$3"; local rc=$?
  local pass viol
  pass=$(grep -m1 '^GDDR5X: PASS' "$2"); viol=$(grep -m1 '^GDDR5X VIOLATIONS:' "$2")
  if [ $rc = 0 ] && [ -n "$pass" ] && [ "$viol" = "GDDR5X VIOLATIONS: 0" ]; then echo "$1: $pass; $viol"; return 0; fi
  echo "$1: FAILED (rc $rc): ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $2)"; return 1
}
# check_neg <id> <expected rule> <plusargs> <logfile>: 0 when the run reported exactly that rule and nothing else
check_neg() {
  local n=$1 rule=$2 args=$3 log=$4 rc rules done_line tbfail
  run "$log" "+NEG=$n,$args"; rc=$?
  rules=$(grep '^GDDR5X RULE-COUNT' "$log" | sed 's/.*\] //; s/: [0-9]*$//' | sort -u)
  done_line=$(grep -c '^GDDR5X: DONE' "$log")
  tbfail=$(grep -c 'GDDR5X: FAIL' "$log")
  if [ $rc = 0 ] && [ "$rules" = "$rule" ] && [ "$done_line" = 1 ] && [ "$tbfail" = 0 ]; then return 0; fi
  NEG_WHY="expected only '$rule', got '$(echo $rules | tr '\n' ' ')' (rc $rc, done $done_line, tb failures $tbfail)"
  return 1
}
ncfg=0
for c in $CONFIGS; do
  IFS=: read -r n w mf dens grade <<<"$c"
  ncfg=$((ncfg + 1))
  build "$n" "$w" "$mf" "$dens" "$grade" || { fail=1; continue; }
  pos "$n" "$d.run.log" "" || fail=1
  pos "$n +DBI=1 +BG=1" "$d.run2.log" "+DBI=1,+BG=1" || fail=1
  pos "$n +QDR=1" "$d.qrun.log" "+QDR=1" || fail=1
  pos "$n +QDR=1 +DBI=1 +BG=1 +PRE=1" "$d.qrun2.log" "+QDR=1,+DBI=1,+BG=1,+PRE=1" || fail=1
done
if [ "$ncfg" -gt 0 ]; then
  IFS=: read -r n w mf dens grade < <(printf '%s\n' $CONFIGS | grep "^$MODE_CONFIG:")
  build "$n" "$w" "$mf" "$dens" "$grade" || fail=1
fi
if [ -x "$S/$MODE_CONFIG/obj/Vtb" ]; then
  d="$S/$MODE_CONFIG"
  for m in $MODES; do
    name=${m%%:*}; args=${m#*:}
    pos "MODE $name ($MODE_CONFIG)" "$d.mode-$name.log" "$args" || fail=1
  done
  for c in $CONTROLS; do
    name=${c%%:*}; args=${c#*:}
    run "$d.control-$name.log" "$args"; rc=$?
    pass=$(grep -m1 '^GDDR5X: PASS' "$d.control-$name.log"); viol=$(grep -m1 '^GDDR5X VIOLATIONS:' "$d.control-$name.log")
    needdata=0
    case " $CONTROL_DATA " in *" $name "*) needdata=1 ;; esac
    if [ $rc = 124 ]; then echo "CONTROL $name ($MODE_CONFIG): FAILED, timeout"; fail=1
    elif [ -z "$pass" ] || [ "$viol" != "GDDR5X VIOLATIONS: 0" ]; then
      if [ $needdata = 1 ] && ! grep -q "^GDDR5X: FAIL (mismatch [1-9]" "$d.control-$name.log"; then
        echo "CONTROL $name ($MODE_CONFIG): FAILED, no data-mismatch signature (the intended failure), see $d.control-$name.log"; fail=1
      else echo "CONTROL $name ($MODE_CONFIG): detected as intended (${pass:-no PASS}; ${viol:-no VIOLATIONS line}; $(grep -m1 '^GDDR5X: FAIL (' "$d.control-$name.log"))"; fi
    else echo "CONTROL $name ($MODE_CONFIG): FAILED, a wrong strap / mode passed cleanly (see $d.control-$name.log)"; fail=1; fi
  done
  IFS='|' read -ra NR <<<"$NEG_RULES"
  for nr in "${NR[@]}"; do
    n=${nr%%:*}; rest=${nr#*:}; rule=${rest%%:*}; args=""
    [ "$rest" != "$rule" ] && args=${rest#*:}
    if check_neg "$n" "$rule" "$args" "$d.neg$n.log"; then echo "NEG $n: caught by exactly $rule"; else echo "NEG $n: FAILED $NEG_WHY (see $d.neg$n.log)"; fail=1; fi
  done
  # the same one-step negatives in QDR mode, and the negatives of the QDR / DDR mode rules
  for nr in "${NR[@]}"; do
    n=${nr%%:*}; rest=${nr#*:}; rule=${rest%%:*}; args="+QDR=1"
    [ "$rest" != "$rule" ] && args="${rest#*:},+QDR=1"
    if check_neg "$n" "$rule" "$args" "$d.qneg$n.log"; then echo "NEG $n +QDR=1: caught by exactly $rule"; else echo "NEG $n +QDR=1: FAILED $NEG_WHY (see $d.qneg$n.log)"; fail=1; fi
  done
  IFS='|' read -ra QR <<<"$QNEG_EXTRA"
  for nr in "${QR[@]}"; do
    n=${nr%%:*}; rule=${nr#*:}
    if check_neg "$n" "$rule" "+QDR=1" "$d.qneg$n.log"; then echo "NEG $n +QDR=1: caught by exactly $rule"; else echo "NEG $n +QDR=1: FAILED $NEG_WHY (see $d.qneg$n.log)"; fail=1; fi
  done
  IFS='|' read -ra DR <<<"$DNEG_EXTRA"
  for nr in "${DR[@]}"; do
    n=${nr%%:*}; rule=${nr#*:}
    if check_neg "$n" "$rule" "+QDR=0" "$d.dneg$n.log"; then echo "NEG $n +QDR=0: caught by exactly $rule"; else echo "NEG $n +QDR=0: FAILED $NEG_WHY (see $d.dneg$n.log)"; fail=1; fi
  done
  # the gate must be able to fail: a wrong rule for a real negative, and a negative id that injects nothing, are both rejected
  if check_neg 9 tFAW "" "$d.bogus1.log"; then echo "GATE SELF-TEST: FAILED, NEG 9 accepted as tFAW"; fail=1; else echo "GATE SELF-TEST: NEG 9 with rule tFAW rejected ($NEG_WHY)"; fi
  if check_neg 36 tFAW "+QDR=1" "$d.bogus3.log"; then echo "GATE SELF-TEST: FAILED, QDR NEG 36 accepted as tFAW"; fail=1; else echo "GATE SELF-TEST: QDR NEG 36 with rule tFAW rejected ($NEG_WHY)"; fi
  if check_neg 99 tRRDS "+QDR=1" "$d.bogus4.log"; then echo "GATE SELF-TEST: FAILED, QDR NEG 99 accepted as tRRDS"; fail=1; else echo "GATE SELF-TEST: bogus QDR NEG 99 rejected ($NEG_WHY)"; fi
  if check_neg 99 tRRDS "" "$d.bogus2.log"; then echo "GATE SELF-TEST: FAILED, NEG 99 accepted as tRRDS"; fail=1; else echo "GATE SELF-TEST: bogus NEG 99 rejected ($NEG_WHY)"; fi
  # rules that cannot be isolated
  for c in $CONFIGS; do
    n=${c%%:*}
    p="$S/$n/gddr5x_params.svh"
    [ -f "$p" ] || continue
    get() { sed -n "s/.*P_$1 = \([0-9]*\);/\1/p" "$p"; }
    trc=$(get TRC); tras=$(get TRAS); trp=$(get TRP); tcke=$(get TCKE); tpd=$(get TPD)
    if [ "$((tras + trp))" -ge "$trc" ]; then echo "NEG tRC ($n): not isolatable, tRAS + tRP = $((tras + trp)) >= tRC = $trc"; else echo "NEG tRC ($n): FAILED tRAS + tRP = $((tras + trp)) < tRC = $trc: add a +NEG run"; fail=1; fi
    if [ "$tcke" = "$tpd" ]; then echo "NEG tCKE / tPD ($n): not isolatable, both are $tcke clocks"; else echo "NEG tCKE / tPD ($n): FAILED the two differ ($tcke / $tpd): add +NEG runs"; fail=1; fi
  done
fi
[ $fail = 0 ] && echo "E2E-GDDR5X: ALL PASS" || { echo "E2E-GDDR5X: FAILURES"; exit 1; }
