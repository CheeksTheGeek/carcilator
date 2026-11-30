#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-SPHBM4 gate under Carcilator. For every (speed bin, WCK period, stack) of the matrix one model is built (tools/sphbm4/build.sh) and run with the
# four random-traffic reference controllers (per-bank and all-bank refresh, RFM, power-down, self refresh) behind the host PHY (WCK, RS(11,9) CA frames,
# 18-lane DQ); every run must print `SPHBM4: PASS (...)` and `SPHBM4 VIOLATIONS: 0`. Then the negative runs: one deliberate one-step violation per
# controller rule (+NEG=<n> of one already built model) must make the device report exactly its rule, and a bogus id must be rejected.
# Usage: tools/sphbm4/run_all.sh <scratch dir>
# Env: NTXN (default 400), NEG_NTXN, SKIP_NEG=1, NEG_ONLY=1, SKIP_EXTRA=1, RUN_TIMEOUT (s, default 1200), CONFIGS ("bin:period_fs:height:die ...").
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
NTXN=${NTXN:-400}
NEG_NTXN=${NEG_NTXN:-400}
RUN_TIMEOUT=${RUN_TIMEOUT:-1200}
CONFIGS=${CONFIGS:-"0:250000:8:32 1:200000:8:24 2:125000:8:32"}
# +NEG id : rule name as the device prints it
# At the slow base configuration (tCK = 2 ns) tRRDS / tRRDL / tFAW (2 / 3 / 16 ns, defined here) are 2 / 4 / 16 ticks and an ACT occupies three row slots, so no command
# sequence can start an ACT closer than the limit: the one-step-short placement does not exist at the pins. Those three are therefore run at a fast configuration
# (NEG_FAST_CFG, tCK = 544 ps) where the limits are 8 / 12 / 62 ticks.
NEG_FAST_CFG=${NEG_FAST_CFG:-"2:68000:8:32"}
NEG_FAST_RULES=${NEG_FAST_RULES:-"4:tRRDL 8:tFAW 22:tRRDS"}
NEG_RULES=${NEG_RULES:-"1:tRCDRD 2:tRP 3:tRAS 5:tCCDL 6:tWTRL 7:tRFCab 9:tWR 10:tRTP 11:tRFCpb 12:tRREFD 13:tXP 14:tRTW 15:RAA(max) 16:tPD 17:tXS 18:tMOD 19:tCCDS 20:tRCDWR 21:tCCDR 23:tMRD 24:tWTRS 25:tDAL 26:tCKSR"}
fail=0
COMMON=(-G PD_EVERY=2 -G SR_EVERY=3)

build() {   # build <dir> <bin> <period> <height> <die> [args]
  local d=$1; shift
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  timeout 3000 "$HERE/tools/sphbm4/build.sh" "$1" "$2" "$3" "$4" "$d" "${@:5}" > "$d.build.log" 2>&1
}

run_pass() {   # run_pass <label> <dir> [extra plusargs]
  local label=$1 d=$2 pass viol
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NTXN=$NTXN ${3:-} > "$d.run.log" 2>&1
  pass=$(grep -m1 '^SPHBM4: PASS' "$d.run.log")
  viol=$(grep -m1 '^SPHBM4 VIOLATIONS:' "$d.run.log")
  if [ -n "$pass" ] && [ "$viol" = "SPHBM4 VIOLATIONS: 0" ]; then echo "$label: $pass; $viol"
  else echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fail=1; fi
}

run_neg() {   # run_neg <dir> <neg id> <rule>
  local d=$1 n=$2 rule=$3 rules applied
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NTXN=$NEG_NTXN +NEG=$n > "$d.neg$n.log" 2>&1
  rules=$(grep -o 'SPHBM4 [^ ]* violated' "$d.neg$n.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
  applied=$(grep -o 'neg-applied [0-9]*' "$d.neg$n.log" | head -1)
  if [ "$rules" = "$rule " ] && [ "${applied:-neg-applied 0}" != "neg-applied 0" ]; then echo "negative NEG=$n $rule: reported exactly $rules(device), $applied: $(grep -m1 'SPHBM4 VIOLATION' "$d.neg$n.log" | cut -c1-190)"
  else echo "negative NEG=$n $rule: WRONG rule set: '$rules' ($applied, see $d.neg$n.log)"; fail=1; fi
}

if [ "${NEG_ONLY:-0}" != 1 ]; then
  for cfg in $CONFIGS; do
    IFS=: read -r bin per ht die <<<"$cfg"
    d=$S/b${bin}_p${per}_h${ht}_g${die}
    if build "$d" "$bin" "$per" "$ht" "$die" "${COMMON[@]}"; then run_pass "bin $bin, WCK period $per fs, ${die}Gb ${ht}-High" "$d"; else echo "bin $bin $per ${die}Gb ${ht}H: BUILD FAILED (see $d.build.log)"; fail=1; fi
  done
  if [ "${SKIP_EXTRA:-0}" != 1 ]; then
    d=$S/g32_h16
    if build "$d" 0 250000 16 32 "${COMMON[@]}"; then run_pass "bin 0, 250000 fs, 32Gb 16-High (64 banks per pseudo channel)" "$d"; else echo "32Gb 16-High: BUILD FAILED"; fail=1; fi
    d=$S/g24_h4
    if build "$d" 0 250000 4 24 "${COMMON[@]}"; then run_pass "bin 0, 250000 fs, 24Gb 4-High (16 banks)" "$d"; else echo "24Gb 4-High: BUILD FAILED"; fail=1; fi
    d=$S/aw2
    if build "$d" 0 250000 8 32 -a 2 "${COMMON[@]}"; then run_pass "bin 0, 250000 fs, AW_L = 2" "$d"; else echo "AW_L=2: BUILD FAILED"; fail=1; fi
    d=$S/md
    if build "$d" 0 250000 8 32 "${COMMON[@]}" -G MD=1; then run_pass "bin 0, 250000 fs, metadata on the ECC lanes" "$d"; else echo "MD: BUILD FAILED"; fail=1; fi
  fi
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  d=$S/b0_p250000_h8_g32
  if build "$d" 0 250000 8 32 "${COMMON[@]}"; then
    for r in $NEG_RULES; do run_neg "$d" "${r%%:*}" "${r#*:}"; done
    IFS=: read -r fbin fper fht fdie <<<"$NEG_FAST_CFG"
    fd=$S/fast_b${fbin}_p${fper}
    if build "$fd" "$fbin" "$fper" "$fht" "$fdie" "${COMMON[@]}"; then
      run_pass "bin $fbin, WCK period $fper fs, ${fdie}Gb ${fht}-High (fast configuration of the tRRD / tFAW negatives)" "$fd"
      for r in $NEG_FAST_RULES; do run_neg "$fd" "${r%%:*}" "${r#*:}"; done
    else echo "fast configuration: BUILD FAILED (see $fd.build.log)"; fail=1; fi
    # the gate must reject an id the controller does not define: no PASS line, an explicit FAIL, never a silent clean run
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NTXN=50 +NEG=99 > "$d.neg99.log" 2>&1
    if grep -q 'SPHBM4: FAIL (unknown NEG id 99' "$d.neg99.log" && ! grep -q '^SPHBM4: PASS' "$d.neg99.log"; then echo "negative NEG=99 (bogus id): rejected by the controller"
    else echo "negative NEG=99 (bogus id): NOT rejected (see $d.neg99.log)"; fail=1; fi
  else echo "negative runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
exit $fail
