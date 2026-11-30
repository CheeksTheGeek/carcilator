#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-GDDR4 gate under Carcilator. For every configuration (density / page option, speed bin, clock period) one model is built (tools/gddr4/build.sh); all
# modes and negative runs are RUN TIME plusargs of that one model.
#  1. Positive run (rtl/gddr4_ref_ctrl/tb_gddr4.sv: random traffic + directed scenarios at the limits): `GDDR4: PASS (...)` and `GDDR4 VIOLATIONS: 0`.
#  2. Mode runs (MODE_CFG): DBI read / write / AC / DC, preamble 2-5, write latency, CL above the minimum, DQ termination, command/address termination (Table 1),
#     mirror function: same two lines.
#  3. Control runs (what the testbench assumes differs from what the device is programmed or strapped to): they must NOT pass: read DBI assumed off, CL assumed
#     one too high, write DBI driven but not programmed, MF strap low on a mirrored command bus, MF strap high on a normal bus.
#  4. Init limit runs (+LIMIT=1): INIT(reset), tATS, tATH met exactly: 0 violations.
#  5. Negative runs: one deliberate one-step violation per rule id (+NEG=<n>, the table NEG_RULES): the device must report exactly that rule (the RULE-COUNT set is
#     the one name) and the run must reach `GDDR4: DONE`. An id the testbench does not know must fail loudly (checked here), and the checker is self-tested to
#     reject a wrong expected rule.
#  6. Rules that cannot be isolated at a configuration are stated with their arithmetic (tRC: tRAS + tRP >= tRC).
# Usage: tools/gddr4/run_all.sh <scratch dir>
# Env: CONFIGS (name:density:page:bin[:tck], default the matrix below), MODE_CFG (default m1g2k3200), JOBS (parallel configurations, default 4), NTXN, RUN_TIMEOUT (s)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
CONFIGS=${CONFIGS:-"g1_2k_3200:1024:2:GDDR4-3200 g1_4k_3200:1024:4:GDDR4-3200 m512_2k_3200:512:2:GDDR4-3200 m512_4k_3200:512:4:GDDR4-3200 m256_3200:256:2:GDDR4-3200 g1_2k_2800:1024:2:GDDR4-2800 g1_2k_2400:1024:2:GDDR4-2400 g1_2k_2000:1024:2:GDDR4-2000 g1_2k_2000_1500:1024:2:GDDR4-2000:1500"}
MODE_CFG=${MODE_CFG:-g1_2k_3200}
JOBS=${JOBS:-4}
NTXN=${NTXN:-400}
NEG_NTXN=${NEG_NTXN:-60}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
# id:rule (the rule name the device prints in GDDR4 RULE-COUNT: the Rust identifier)
NEG_RULES=${NEG_RULES:-"1:tRCDRD 2:tRCDWR 3:tRAS 4:tRP 5:tWR 6:tRTP 7:tRFC 8:tRRD 9:tFAW 10:tCCD 11:tCCD 12:tWTR 13:tRTW 14:tMRD 15:tRC 16:tDAL 17:tRP 18:tDL 19:tCKE 20:tCKE 21:tPDIX 22:tXSNR 23:tXSRD
 31:INIT_reset 34:INIT_termination 36:STATE 37:CMD_cycle2 38:CMD_reserved 39:ADDR_a20 40:ADDR_range 41:DTD_state 42:SRE_state 43:CKE_entry 44:CKE_exit 45:CKE_access 46:tREFC 47:X_command
 48:MR_select 49:MR_reserved 50:MR_cl 51:MR_wl 52:MR_wr 53:MR_ras 54:MR_lpterm 55:tWL 56:tDQSS 57:tDQSS 58:tWPRE 59:tWPST 60:tWPST 61:tDQSH 62:tDQSL 63:tDSS 64:tDSH 65:tDS 66:tDH 67:X_data
 68:tIS 69:tIH 70:VID_access 71:INIT_wait 72:INIT_order 73:INIT_incomplete 74:tATS 75:tATH 76:tCK 77:tCK 78:tCH 79:tCL 80:FREQ"}
MODES=${MODES:-"rdbi-dc:+RDBI=1 wdbi-dc:+WDBI=1 dbi-dc:+RDBI=1,+WDBI=1 dbi-ac:+RDBI=1,+WDBI=1,+AC=1 pre2:+PRE=2 pre3:+PRE=3 pre4:+PRE=4 pre5:+PRE=5 wl4:+WL=4 wl5:+WL=5 clx1:+CLX=1 term3:+TERM=3 ca120:+CATERM=1 ca240:+CATERM=2 mirror:+MF=1 all:+RDBI=1,+WDBI=1,+AC=1,+PRE=4,+WL=4,+CLX=1,+TERM=3,+CATERM=2,+MF=1"}
CONTROLS=${CONTROLS:-"read-dbi-assumed-off:+RDBI=1,+XRDBI=0 cl-assumed-high:+CLERR=1 wdbi-not-programmed:+WDBI=1,+PWDBI=0 mf-strap-low:+MF=1,+STRAP_MF=0 mf-strap-high:+STRAP_MF=1"}
# negatives that need an eight-bank device / a row width below 13 bits
NEG_NEEDS_8BANK=" 9 "
NEG_NEEDS_ROW12=" 40 "
fail=0
run() { # <config dir> <logfile> <plusargs comma separated>
  local d=$1 log=$2; shift 2
  # shellcheck disable=SC2086
  timeout "$RUN_TIMEOUT" taskset -c 1-15,17-31 "$d/obj/Vtb" $(echo "$1" | tr ',' ' ') > "$log" 2>&1
}
# check_neg <logfile> <expected rule>: the RULE-COUNT set is exactly the rule, the run reached DONE and the testbench reported no schedule failure
check_neg() {
  local log=$1 rule=$2 rules done_line tbfail
  rules=$(grep '^GDDR4 RULE-COUNT' "$log" | sed 's/.*\] //; s/: [0-9]*$//' | sort -u)
  done_line=$(grep -c '^GDDR4: DONE' "$log")
  tbfail=$(grep -c 'GDDR4: FAIL' "$log")
  [ "$rules" = "$rule" ] && [ "$done_line" = 1 ] && [ "$tbfail" = 0 ]
}
do_config() { # <name> <density> <page> <bin> [tck]
  local name=$1 dens=$2 page=$3 bin=$4 tck=${5:-} d="$S/$1" out="$S/$1.result" targs=""
  : > "$out"
  [ -n "$tck" ] && targs="-t $tck"
  mkdir -p "$d"
  # shellcheck disable=SC2086
  if ! timeout 3000 "$HERE/tools/gddr4/build.sh" "$dens" "$page" "$bin" "$d" $targs -G NTXN=$NTXN > "$d.build.log" 2>&1 || [ ! -x "$d/obj/Vtb" ]; then
    echo "FAIL $name: BUILD FAILED (see $d.build.log)" >> "$out"; return
  fi
  run "$d" "$d.run.log" "+NTXN=$NTXN"
  local pass viol
  pass=$(grep -m1 '^GDDR4: PASS' "$d.run.log"); viol=$(grep -m1 '^GDDR4 VIOLATIONS:' "$d.run.log")
  if [ -n "$pass" ] && [ "$viol" = "GDDR4 VIOLATIONS: 0" ]; then echo "OK $name: $pass; $viol" >> "$out"; else echo "FAIL $name: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)" >> "$out"; fi
  if [ "$name" = "$MODE_CFG" ]; then
    local m c
    for m in $MODES; do
      run "$d" "$d.mode-${m%%:*}.log" "+NTXN=$NTXN,${m#*:}"
      pass=$(grep -m1 '^GDDR4: PASS' "$d.mode-${m%%:*}.log"); viol=$(grep -m1 '^GDDR4 VIOLATIONS:' "$d.mode-${m%%:*}.log")
      if [ -n "$pass" ] && [ "$viol" = "GDDR4 VIOLATIONS: 0" ]; then echo "OK MODE ${m%%:*} ($name): $pass; $viol" >> "$out"; else echo "FAIL MODE ${m%%:*} ($name): ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.mode-${m%%:*}.log)" >> "$out"; fi
    done
    for c in $CONTROLS; do
      run "$d" "$d.control-${c%%:*}.log" "+NTXN=$NTXN,${c#*:}"
      pass=$(grep -m1 '^GDDR4: PASS' "$d.control-${c%%:*}.log"); viol=$(grep -m1 '^GDDR4 VIOLATIONS:' "$d.control-${c%%:*}.log")
      if [ -z "$pass" ] || [ "$viol" != "GDDR4 VIOLATIONS: 0" ]; then echo "OK CONTROL ${c%%:*} ($name): detected as intended (${pass:-no PASS}; ${viol:-no VIOLATIONS line})" >> "$out"; else echo "FAIL CONTROL ${c%%:*} ($name): a wrong assumption passed cleanly (see $d.control-${c%%:*}.log)" >> "$out"; fi
    done
  fi
  # init limit runs
  local n
  for n in 31 74 75; do
    run "$d" "$d.limit$n.log" "+NEG=$n,+LIMIT=1"
    pass=$(grep -m1 '^GDDR4: PASS' "$d.limit$n.log"); viol=$(grep -m1 '^GDDR4 VIOLATIONS:' "$d.limit$n.log")
    if [ -n "$pass" ] && [ "$viol" = "GDDR4 VIOLATIONS: 0" ]; then echo "OK LIMIT $n ($name): met exactly, $viol" >> "$out"; else echo "FAIL LIMIT $n ($name): ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.limit$n.log)" >> "$out"; fi
  done
  # negatives
  local banks rowbits tras trp trc nr id rule
  banks=$(sed -n 's/.*P_BANKS = \([0-9]*\);/\1/p' "$d/gddr4_params.svh"); rowbits=$(sed -n 's/.*P_ROW_BITS = \([0-9]*\);/\1/p' "$d/gddr4_params.svh")
  tras=$(sed -n 's/.*T_RAS = \([0-9]*\);/\1/p' "$d/gddr4_params.svh"); trp=$(sed -n 's/.*T_RP = \([0-9]*\);/\1/p' "$d/gddr4_params.svh"); trc=$(sed -n 's/.*T_RC = \([0-9]*\);/\1/p' "$d/gddr4_params.svh")
  for nr in $NEG_RULES; do
    id=${nr%%:*}; rule=${nr#*:}
    if [ "$banks" != 8 ] && [[ "$NEG_NEEDS_8BANK" == *" $id "* ]]; then echo "OK NEG $id ($name): not applicable, $banks-bank device (tFAW applies to eight-bank devices only)" >> "$out"; continue; fi
    if [ "$rowbits" -ge 13 ] && [[ "$NEG_NEEDS_ROW12" == *" $id "* ]]; then echo "OK NEG $id ($name): not applicable, $rowbits row bits use every A12:A0 row code" >> "$out"; continue; fi
    if [ "$id" = 15 ] && [ "$((tras + trp))" -gt "$((trc - 1))" ]; then echo "OK NEG 15 ($name): tRC not isolatable, tRAS + tRP = $((tras + trp)) > tRC - 1 = $((trc - 1)) (an ACTIVATE one clock before tRC is also before the end of tRP)" >> "$out"; continue; fi
    if [ "$id" = 76 ]; then
      # the first pulse of the shortened clock is judged against the previous period's tCH / tCL: isolatable only when both fit in the new period
      local tch tcl tmin tjit
      tch=$(sed -n 's/.*T_CH_PS = \([0-9]*\);/\1/p' "$d/gddr4_params.svh"); tcl=$(sed -n 's/.*T_CL_PS = \([0-9]*\);/\1/p' "$d/gddr4_params.svh")
      tmin=$(sed -n 's/.*T_TCK_ON_MIN = \([0-9]*\);/\1/p' "$d/gddr4_params.svh"); tjit=$(sed -n 's/.*T_JIT = \([0-9]*\);/\1/p' "$d/gddr4_params.svh")
      if [ "$((tch + tcl))" -gt "$((tmin - tjit - 1))" ]; then echo "OK NEG 76 ($name): tCK(min) not isolatable at this clock, tCH + tCL of the running period = $((tch + tcl)) ps > the shortened period $((tmin - tjit - 1)) ps (the first pulse of the new period is also a tCH / tCL violation)" >> "$out"; continue; fi
    fi
    run "$d" "$d.neg$id.log" "+NEG=$id,+NTXN=$NEG_NTXN"
    if check_neg "$d.neg$id.log" "$rule"; then echo "OK NEG $id ($name): caught by exactly $rule" >> "$out"; else echo "FAIL NEG $id ($name): expected only '$rule', got '$(grep '^GDDR4 RULE-COUNT' "$d.neg$id.log" | sed 's/.*\] //; s/: [0-9]*$//' | sort -u | tr '\n' ' ')' (see $d.neg$id.log)" >> "$out"; fi
  done
  # a negative id the testbench does not know fails loudly
  run "$d" "$d.neg999.log" "+NEG=999"
  if grep -q '^GDDR4: FAIL unknown NEG id 999' "$d.neg999.log" && ! grep -q '^GDDR4: \(PASS\|DONE\)' "$d.neg999.log"; then echo "OK NEG 999 ($name): rejected as an unknown id" >> "$out"; else echo "FAIL NEG 999 ($name): a bogus id was not rejected (see $d.neg999.log)" >> "$out"; fi
}
# self-test of the checker: a right rule passes, a wrong one fails
selftest() {
  local f="$S/selftest.log"
  printf 'GDDR4 RULE-COUNT [x] tCCD: 1\nGDDR4: DONE (x)\n' > "$f"
  check_neg "$f" tCCD || { echo "FAIL selftest: the checker rejects the right rule"; return 1; }
  check_neg "$f" tRRD && { echo "FAIL selftest: the checker accepts a wrong rule"; return 1; }
  printf 'GDDR4 RULE-COUNT [x] tCCD: 1\nGDDR4 RULE-COUNT [x] tDQSS: 4\nGDDR4: DONE (x)\n' > "$f"
  check_neg "$f" tCCD && { echo "FAIL selftest: the checker accepts an extra rule"; return 1; }
  printf 'GDDR4: DONE (x)\n' > "$f"
  check_neg "$f" tCCD && { echo "FAIL selftest: the checker accepts a run with no violation"; return 1; }
  echo "OK selftest: the checker accepts only the one expected rule"
}
selftest || fail=1
pids=()
n=0
for cfg in $CONFIGS; do
  IFS=: read -r name dens page bin tck <<< "$cfg"
  do_config "$name" "$dens" "$page" "$bin" "$tck" &
  pids+=($!)
  n=$((n + 1))
  if [ $((n % JOBS)) = 0 ]; then wait "${pids[@]}"; pids=(); fi
done
[ ${#pids[@]} -gt 0 ] && wait "${pids[@]}"
for cfg in $CONFIGS; do
  name=${cfg%%:*}
  cat "$S/$name.result"
done
nfail=$(cat "$S"/*.result | grep -c '^FAIL')
nok=$(cat "$S"/*.result | grep -c '^OK')
echo "E2E-GDDR4: $nok ok, $nfail failed"
[ "$nfail" = 0 ] && [ $fail = 0 ] && echo "E2E-GDDR4: ALL PASS" || { echo "E2E-GDDR4: FAILURES"; exit 1; }
