#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-HBM4 gate under Carcilator. For every (stack, data rate) of the matrix one model is built (tools/hbm4/build.sh) and run with the
# random-traffic controller (per-bank and all-bank refresh, RFM, power-down, self refresh); every run must print `HBM4: PASS (...)` and
# `HBM4 VIOLATIONS: 0`. The all-features build (CA / data parity, DBIac, metadata) and the SPHBM4 shell variant follow. Then the negative runs:
# one deliberate one-step violation per controller rule (+NEG=<n> of one already built model) must make the device report exactly its rule.
# Usage: tools/hbm4/run_all.sh <scratch dir>
# Env: RATES (default "4800 6400 8000"), NTXN (default 4000), NEG_NTXN, SKIP_NEG=1, NEG_ONLY=1, SKIP_EXTRA=1, RUN_TIMEOUT (s, default 900).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
RATES=${RATES:-"4800 6400 8000"}
NTXN=${NTXN:-4000}
NEG_NTXN=${NEG_NTXN:-4000}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
# +NEG id : rule name as the device prints it
NEG_RULES=${NEG_RULES:-"1:tRCDRD 2:tRP 3:tRAS 4:tRRDL 5:tCCDL 6:tWTRL 7:tRFCab 8:tFAW 9:tWR 10:tRTP 11:tRFCpb 12:tRREFD 13:tXP 14:tRTW 15:RAAMMT 16:tPD 17:tXS 18:tMOD 19:tCCDS 20:tRCDWR 21:tCCDR 22:tRRDS 23:tMRD 24:tWTRS 25:tDAL 26:tCKSR"}
fail=0
COMMON=(-G PD_EVERY=3 -G SR_EVERY=4)

build() {   # build <dir> <die> <height> <rate> [args]
  local d=$1; shift
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  timeout 3000 "$HERE/tools/hbm4/build.sh" "$1" "$2" "$3" "$d" "${@:4}" > "$d.build.log" 2>&1
}

run_pass() {   # run_pass <label> <dir> [extra plusargs]
  local label=$1 d=$2 pass viol
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NTXN=$NTXN ${3:-} > "$d.run.log" 2>&1
  pass=$(grep -m1 '^HBM4: PASS' "$d.run.log")
  viol=$(grep -m1 '^HBM4 VIOLATIONS:' "$d.run.log")
  if [ -n "$pass" ] && [ "$viol" = "HBM4 VIOLATIONS: 0" ]; then echo "$label: $pass; $viol"
  else echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fail=1; fi
}

run_neg() {   # run_neg <dir> <neg id> <rule>
  local d=$1 n=$2 rule=$3 rules applied
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NTXN=$NEG_NTXN +NEG=$n > "$d.neg$n.log" 2>&1
  rules=$(grep -o 'HBM4 [A-Za-z_()0-9]* violated' "$d.neg$n.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
  applied=$(grep -o 'neg-applied [0-9]*' "$d.neg$n.log" | head -1)
  if [ "$rules" = "$rule " ] && [ "${applied:-neg-applied 0}" != "neg-applied 0" ]; then echo "negative NEG=$n $rule: reported exactly $rules(device), $applied: $(grep -m1 'HBM4 VIOLATION' "$d.neg$n.log" | cut -c1-190)"
  else echo "negative NEG=$n $rule: WRONG rule set: '$rules' ($applied, see $d.neg$n.log)"; fail=1; fi
}

if [ "${NEG_ONLY:-0}" != 1 ]; then
  for r in $RATES; do
    d=$S/g24_h8_$r
    if build "$d" 24 8 "$r" "${COMMON[@]}"; then run_pass "24Gb 8-High $r Mbps" "$d"; else echo "24Gb 8-High $r: BUILD FAILED (see $d.build.log)"; fail=1; fi
  done
  if [ "${SKIP_EXTRA:-0}" != 1 ]; then
    d=$S/g32_h16_6400
    if build "$d" 32 16 6400 "${COMMON[@]}"; then run_pass "32Gb 16-High 6400 Mbps (64 banks per pseudo channel)" "$d"; else echo "32Gb 16-High: BUILD FAILED"; fail=1; fi
    d=$S/g24_h4_5600
    if build "$d" 24 4 5600 "${COMMON[@]}"; then run_pass "24Gb 4-High 5600 Mbps (16 banks)" "$d"; else echo "24Gb 4-High: BUILD FAILED"; fail=1; fi
    d=$S/feat_6400
    if build "$d" 24 8 6400 "${COMMON[@]}" -G WDBI=1 -G RDBI=1 -G WPAR=1 -G RPAR=1 -G MD=1; then run_pass "24Gb 8-High 6400 Mbps CA/data parity + DBIac + metadata" "$d"; else echo "feat: BUILD FAILED"; fail=1; fi
    # the IEEE 1500 port during tINIT3 (temperature, device id, soft lane repair with read-back) and the repaired lanes in use: column bus C3 + DWORD0 byte 0 DQ3 (PORT=1), row bus R2 + the same byte (PORT=2)
    d=$S/port_6400
    if build "$d" 24 8 6400 "${COMMON[@]}" -G PORT=1 -G INIT3_US=40; then run_pass "24Gb 8-High 6400 Mbps IEEE 1500 port + column lane repair C3 + DQ3" "$d"; else echo "port: BUILD FAILED"; fail=1; fi
    d=$S/port_row_6400
    if build "$d" 24 8 6400 "${COMMON[@]}" -G PORT=2 -G INIT3_US=40; then run_pass "24Gb 8-High 6400 Mbps IEEE 1500 port + row lane repair R2 + DQ3" "$d"; else echo "port_row: BUILD FAILED"; fail=1; fi
    # every other IEEE 1500 instruction of 13.5 (PORT=3: boundary scan, CHANNEL_ID, CHANNEL_TEMPERATURE, WOSC, HS_REP_CAP, repairs, SELF_REP, MBIST, ECS_ERROR_LOG against the tables) and CHANNEL_DISABLE (PORT=4)
    d=$S/port3_6400
    if build "$d" 24 8 6400 "${COMMON[@]}" -G PORT=3 -G INIT3_US=400; then run_pass "24Gb 8-High 6400 Mbps IEEE 1500: all test instructions" "$d"; else echo "port3: BUILD FAILED"; fail=1; fi
    d=$S/port4_6400
    if build "$d" 24 8 6400 "${COMMON[@]}" -G PORT=4 -G INIT3_US=40; then run_pass "24Gb 8-High 6400 Mbps IEEE 1500: CHANNEL_DISABLE" "$d"; else echo "port4: BUILD FAILED"; fail=1; fi
    # the loopback test modes (JESD270-4A 6.8) with their own testbench (rtl/hbm4_ref_ctrl/tb_hbm4_lb.sv): DWORD preset / register / MISR / LFSR / LFSR compare / sticky read in power-down, the AWORD modes
    # with CK stopped and the instructions DWORD_MISR, AWORD_MISR, READ_LFSR_COMPARE_STICKY (a second build with write parity at PL 2 and one injected error)
    d=$S/lb_6400
    if build "$d" 24 8 6400 -T tb_hbm4_lb.sv; then run_pass "24Gb 8-High 6400 Mbps loopback modes (MR7, AWORD_MISR_CONFIG, DWORD_MISR, AWORD_MISR, sticky)" "$d"; else echo "lb: BUILD FAILED"; fail=1; fi
    d=$S/lbp_6400
    if build "$d" 24 8 6400 -T tb_hbm4_lb.sv -G WPAR=1 -G MD=1 -G PL=2; then run_pass "24Gb 8-High 6400 Mbps loopback modes + write parity (PL 2, one injected error)" "$d"; else echo "lbp: BUILD FAILED"; fail=1; fi
    d=$S/sphbm4_6400
    if build "$d" 24 8 6400 -s "${COMMON[@]}"; then run_pass "SPHBM4 internal channel 6400 Mbps (no DBI / DPAR pins)" "$d"; else echo "sphbm4: BUILD FAILED"; fail=1; fi
  fi
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  d=$S/g24_h8_6400
  if build "$d" 24 8 6400 "${COMMON[@]}"; then
    for r in $NEG_RULES; do run_neg "$d" "${r%%:*}" "${r##*:}"; done
    # the IEEE 1500 port negatives (ids 201-207 are driven by the testbench of the PORT build)
    d=$S/port_6400
    if build "$d" 24 8 6400 "${COMMON[@]}" -G PORT=1 -G INIT3_US=40; then
      for r in 201:tCKTP 202:tCKTPH 203:tCKTPL 204:tWRSTL 205:tWINIT1 206:tSLREP 207:WSP\(protocol\); do n=${r%%:*}; rule=$(echo "${r##*:}" | tr -d '\\'); run_neg "$d" "$n" "$rule"; done
    else echo "negative port runs: BUILD FAILED"; fail=1; fi
    d=$S/port4_6400
    if build "$d" 24 8 6400 "${COMMON[@]}" -G PORT=4 -G INIT3_US=40; then run_neg "$d" 208 "WSP(protocol)"; else echo "negative port4 run: BUILD FAILED"; fail=1; fi
    # the loopback negatives (ids 301-307 are driven by tb_hbm4_lb.sv): one deliberate one-step violation each; 307 needs write parity without WDBI / ECC
    d=$S/lb_6400
    if build "$d" 24 8 6400 -T tb_hbm4_lb.sv; then
      for r in 301:LB\(command\) 302:LB\(command\) 303:LB\(both\) 304:AWORD\(entry\) 305:tSMISR 306:tCMISR 308:tDCMM 309:MODE\(command\); do n=${r%%:*}; rule=$(echo "${r##*:}" | tr -d '\\'); run_neg "$d" "$n" "$rule"; done
      timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG=399 > "$d.neg399.log" 2>&1
      if grep -q 'HBM4: FAIL (unknown NEG id 399' "$d.neg399.log" && ! grep -q '^HBM4: PASS' "$d.neg399.log"; then echo "negative NEG=399 (bogus id, loopback testbench): rejected"; else echo "negative NEG=399: NOT rejected (see $d.neg399.log)"; fail=1; fi
    else echo "negative loopback runs: BUILD FAILED"; fail=1; fi
    # a DCA code at a clock below fCKDCA = 1200 MHz: 4800 Mb/s with tCK 833.336 ps
    d=$S/lb4800
    if build "$d" 24 8 4800 -T tb_hbm4_lb.sv -t 833336; then run_neg "$d" 310 fCKDCA; else echo "negative lb4800 run: BUILD FAILED"; fail=1; fi
    d=$S/lb7_6400
    if build "$d" 24 8 6400 -T tb_hbm4_lb.sv -G WPAR=1 -G WDBI=0 -G MD=0; then run_neg "$d" 307 "LB(parity)"; else echo "negative lb7 run: BUILD FAILED"; fail=1; fi
    d=$S/g24_h8_6400
    # the gate must reject an id the controller does not define: no PASS line, an explicit FAIL, never a silent clean run
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NTXN=50 +NEG=99 > "$d.neg99.log" 2>&1
    if grep -q 'HBM4: FAIL (unknown NEG id 99' "$d.neg99.log" && ! grep -q '^HBM4: PASS' "$d.neg99.log"; then echo "negative NEG=99 (bogus id): rejected by the controller"
    else echo "negative NEG=99 (bogus id): NOT rejected (see $d.neg99.log)"; fail=1; fi
  else echo "negative runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
exit $fail
