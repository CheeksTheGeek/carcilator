#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-HBM3 gate under Carcilator. For every data rate of the matrix one model is built (tools/hbm3/build.sh) and run with the random-traffic
# controller (both pseudo channels, all-bank and per-bank refresh, power-down with and without clock stop, self refresh, mode register
# writes). Every run must print `HBM3: PASS (...)`, `HBM3 VIOLATIONS: 0` and the errors the device detected (CA / data parity) must equal the
# number the controller injected (0). Extra configurations: DBI + data/CA parity + on-die ECC pins + severity (PL 2), other stack heights.
# Then the negative runs: one deliberate one-step (one clock) violation per controller rule (+NEG=<n> of one already built model) must make
# the device report exactly that rule and no other.
# Usage: tools/hbm3/run_all.sh <scratch dir>
# Env: HEIGHTS (stack height:die Gb list of the extra configurations, default "4:8 12:16 16:32"), RATES (default "48 52 56 60 64 68 72 76 80"), NTXN (default 1500), NEG_RULES, NEG_NTXN (600), SKIP_NEG=1, SKIP_EXTRA=1, NEG_ONLY=1, RUN_TIMEOUT (s, 900).
#      LONG=1: also a soak run of every data rate (+SEED=7 +NTXN=${LONG_NTXN:-100000}, LONG_TIMEOUT s default 14400) that must PASS with VIOLATIONS: 0.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
RATES=${RATES:-"48 52 56 60 64 68 72 76 80"}
NTXN=${NTXN:-1500}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
NEG_NTXN=${NEG_NTXN:-600}
CPUS=${CPUS:-1-15,17-31}
COMMON=(-G NTXN=$NTXN -G PD_EVERY=7 -G SR_EVERY=11 -G MRS_EVERY=9)
# NEG id:rule (the rule name as the device prints it)
NEG_RULES=${NEG_RULES:-"1:tRCDRD 2:tRCDWR 3:tRAS 4:tRTP 5:tWR 6:tRP 7:tRC 8:tDAL 9:tRRDL 10:tRRDS 11:tFAW 12:tCCDL 13:tCCDS 14:tCCDR 15:tWTRL 16:tWTRS 17:tRTW 18:tPPD 19:tRFCab 20:tRFCpb 21:tRREFD 22:tMRD 23:tMOD 24:tPD 25:tXP 26:tCKSR 27:tXS 28:tCKPDE 29:tCKPDX"}
fail=0

build() {
  local d=$1; shift
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  CPUS=$CPUS timeout 3000 "$HERE/tools/hbm3/build.sh" "$1" "$d" "${COMMON[@]}" "${@:2}" > "$d.build.log" 2>&1
}

build_lb() {
  local d=$1; shift
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  CPUS=$CPUS timeout 3000 "$HERE/tools/hbm3/build.sh" "${LBRATE:-64}" "$d" -T rtl/hbm3_ref_ctrl/tb_hbm3_lb.sv "$@" > "$d.build.log" 2>&1
}

run_pass() {
  local label=$1 d=$2 pass viol det exp
  timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" ${3:-} > "$d.run.log" 2>&1
  pass=$(grep -m1 '^HBM3: PASS' "$d.run.log")
  viol=$(grep -m1 '^HBM3 VIOLATIONS:' "$d.run.log")
  det=$(grep -m1 '^HBM3 DEVICE-DETECTED:' "$d.run.log" | sed 's/^HBM3 DEVICE-DETECTED: //')
  exp=$(grep -m1 '^HBM3 BFM EXPECTED-DETECTIONS:' "$d.run.log" | sed 's/^HBM3 BFM EXPECTED-DETECTIONS: //')
  if [ -n "$pass" ] && [ "$viol" = "HBM3 VIOLATIONS: 0" ] && [ "$det" = "$exp" ]; then
    echo "$label: $pass; $viol; detected errors == injected ($det)"
  else
    echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line}; detected '$det' injected '$exp' (see $d.run.log)"; fail=1
  fi
}

run_neg() {
  local label=$1 d=$2 n=$3 rule=$4 rules
  timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" +NEG=$n +NTXN=$NEG_NTXN > "$d.neg$n.log" 2>&1
  rules=$(grep -o 'HBM3 [^ ]* violated' "$d.neg$n.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
  if [ "$rules" = "$rule " ]; then
    echo "negative $label NEG=$n $rule: reported exactly $rules(device): $(grep -m1 'HBM3 VIOLATION' "$d.neg$n.log" | cut -c1-200)"
  else
    echo "negative $label NEG=$n $rule: WRONG rule set: '$rules' (see $d.neg$n.log)"; fail=1
  fi
}

if [ "${NEG_ONLY:-0}" != 1 ]; then
  for r in $RATES; do
    d=$S/r$r
    if ! build "$d" "$r"; then echo "rate $r: BUILD FAILED (see $d.build.log)"; fail=1; continue; fi
    run_pass "rate $(echo "$r" | sed 's/\(.\)$/.\1/') Gb/s" "$d"
    if [ "${LONG:-0}" = 1 ]; then RUN_TIMEOUT=${LONG_TIMEOUT:-14400} run_pass "rate $(echo "$r" | sed 's/\(.\)$/.\1/') Gb/s long" "$d" "+SEED=7 +NTXN=${LONG_NTXN:-100000}"; fi
  done
  if [ "${SKIP_EXTRA:-0}" != 1 ]; then
    # DBI, write and read data parity (PL 2), CA parity, on-die ECC pins and severity reporting
    d=$S/r64_feat
    if build "$d" 64 -f "--wdbi --rdbi --wpar --rpar --pl 2 --capar --md --sevr"; then run_pass "6.4 Gb/s DBI + parity (PL 2) + CA parity + ECC pins + SEV" "$d"; else echo "feat: BUILD FAILED (see $d.build.log)"; fail=1; fi
    d=$S/r80_feat4
    if build "$d" 80 -f "--wdbi --rdbi --wpar --rpar --pl 4 --capar --md --sevr"; then run_pass "8.0 Gb/s DBI + parity (PL 4) + CA parity + ECC pins + SEV" "$d"; else echo "feat4: BUILD FAILED (see $d.build.log)"; fail=1; fi
    # other stack heights: 4-high (one SID), 12-high (three SIDs), 16-high (four SIDs, 32 Gb dies)
    for cfg in ${HEIGHTS:-"4:8" "12:16" "16:32"}; do
      h=${cfg%%:*}; dg=${cfg##*:}
      d=$S/r64_h$h
      if build "$d" 64 -s "$h" -d "$dg"; then run_pass "6.4 Gb/s ${h}-high ${dg} Gb dies" "$d"; else echo "h$h: BUILD FAILED (see $d.build.log)"; fail=1; fi
    done
    # the IEEE 1500 port during tINIT3 (temperature, device id, soft lane repair with read-back) and the repaired lanes in use: column bus C3 + DWORD0 byte 0 DQ3 (PORT=1), row bus R2 + the same byte (PORT=2)
    d=$S/r64_port
    if build "$d" 64 -G PORT=1 -G INIT3_PS=80000000; then run_pass "6.4 Gb/s IEEE 1500 port + column lane repair C3 + DQ3" "$d"; else echo "port: BUILD FAILED (see $d.build.log)"; fail=1; fi
    d=$S/r64_port_row
    if build "$d" 64 -G PORT=2 -G INIT3_PS=80000000; then run_pass "6.4 Gb/s IEEE 1500 port + row lane repair R2 + DQ3" "$d"; else echo "port_row: BUILD FAILED (see $d.build.log)"; fail=1; fi
    # every other IEEE 1500 instruction of 13.5 (boundary scan EXTEST_RX / EXTEST_TX, CHANNEL_ID, CHANNEL_TEMPERATURE, WOSC, HS_REP_CAP, HARD / SOFT_REPAIR, SELF_REP, MBIST, ECS_ERROR_LOG; PORT=3 checks every expected value against the tables) and CHANNEL_DISABLE (PORT=4)
    d=$S/r64_port3
    if build "$d" 64 -G PORT=3 -G INIT3_PS=300000000; then run_pass "6.4 Gb/s IEEE 1500: all test instructions" "$d"; else echo "port3: BUILD FAILED (see $d.build.log)"; fail=1; fi
    d=$S/r64_port4
    if build "$d" 64 -G PORT=4 -G INIT3_PS=80000000; then run_pass "6.4 Gb/s IEEE 1500: CHANNEL_DISABLE" "$d"; else echo "port4: BUILD FAILED (see $d.build.log)"; fail=1; fi
    # the loopback test modes (JESD238B.01 6.8) with their own testbench (rtl/hbm3_ref_ctrl/tb_hbm3_lb.sv, no random traffic): DWORD preset / register / MISR / LFSR / LFSR compare / sticky read in
    # power-down, the AWORD MISR / register / compare modes with CK stopped, and the IEEE 1500 instructions DWORD_MISR, AWORD_MISR, READ_LFSR_COMPARE_STICKY (one run with write parity at PL 2)
    d=$S/lb
    if build_lb "$d" -f "--wdbi --rdbi"; then run_pass "6.4 Gb/s loopback modes (MR7, AWORD_MISR_CONFIG, DWORD_MISR, AWORD_MISR, sticky)" "$d"; else echo "lb: BUILD FAILED (see $d.build.log)"; fail=1; fi
    d=$S/lb_par
    if build_lb "$d" -f "--wdbi --rdbi --wpar --rpar --pl 2 --md"; then run_pass "6.4 Gb/s loopback modes + write parity (PL 2, one injected error)" "$d"; else echo "lb_par: BUILD FAILED (see $d.build.log)"; fail=1; fi
    # parity latency 0 / 1 / 3 and a different write latency
    d=$S/r72_pl
    if build "$d" 72 -f "--wpar --rpar --pl 1 --wl 8 --rl 22"; then run_pass "7.2 Gb/s PL 1, WL 8, RL 22" "$d"; else echo "pl: BUILD FAILED (see $d.build.log)"; fail=1; fi
  fi
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  d=$S/r64
  if build "$d" 64; then
    for r in $NEG_RULES; do n=${r%%:*}; rule=${r##*:}; run_neg "controller" "$d" "$n" "$rule"; done
  else echo "negative controller runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
  # the IEEE 1500 port negatives (ids 201-207 are driven by the testbench of the PORT build)
  d=$S/r64_port
  if build "$d" 64 -G PORT=1 -G INIT3_PS=80000000; then
    for r in 201:tCKTP 202:tCKTPH 203:tCKTPL 204:tWRSTL 205:tWINIT1 206:tSLREP 207:WSP\(protocol\); do n=${r%%:*}; rule=$(echo "${r##*:}" | tr -d '\\'); run_neg "port" "$d" "$n" "$rule"; done
  else echo "negative port runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
  d=$S/r64_port4
  if build "$d" 64 -G PORT=4 -G INIT3_PS=80000000; then run_neg "port" "$d" 208 "WSP(protocol)"; else echo "negative port4 run: BUILD FAILED (see $d.build.log)"; fail=1; fi
  # the loopback negatives (ids 301-306 are driven by tb_hbm3_lb.sv): one deliberate one-step violation each
  d=$S/lb
  if build_lb "$d" -f "--wdbi --rdbi"; then
    for r in 301:LB\(command\) 302:LB\(command\) 303:LB\(both\) 304:AWORD\(entry\) 305:tSMISR 306:tCMISR 308:tDCMM 309:DCM\(mode\); do n=${r%%:*}; rule=$(echo "${r##*:}" | tr -d '\\'); run_neg "loopback" "$d" "$n" "$rule"; done
  else echo "negative loopback runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
  # a DCA code at a clock below fCKDCA = 1200 MHz: the 4.8 Gb/s bin (tCK 836 ps)
  d=$S/lb48
  if LBRATE=48 build_lb "$d" -f "--wdbi --rdbi"; then run_neg "dca" "$d" 310 fCKDCA; else echo "negative dca run: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
exit $fail
