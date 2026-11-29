#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E gate of the MIG-shaped DDR4 shell under Carcilator.
#   1. port re-check of the nine generated shells (x64, x72 ECC, AXI, x16 parts, single-ended clock, dual UDIMM, dual RDIMM, quad LRDIMM) against
#      docs/ref/mig_ddr4_ports.json
#   2. build the testbenches (tools/mig/build.sh): native x64 / x72 ECC / AXI x64 / x16 parts / single-ended clock / two ranks / two ranks ECC, an
#      untrainable board, and the attach-at-DFI shell with an independent DFI master (tools/mig/build_dfim.sh)
#   3. each run composed (pins + the DDR4 device models, timing checker on, the PHY calibrates first) and fast (+DDR4_PATH=fast): PASS, 0 device / DFI / MIG
#      violations; composed and fast must report the same traffic and the same number of ui cycles up to the calibration time; wall times
#   4. controller timing bugs +MIG_NEG=1..10: the device checker must report exactly that rule
#   5. application protocol misuse +MISUSE=1..5: the MIG-* rule must be reported
#   6. training (the PHY calibrates against the board of the testbench before init_calib_complete; an untrainable board fails by a named reason),
#      rank negatives (+MIG_NEG=11 / 12 / 14), the independent DFI master with its fault runs
# Usage: tools/mig/run_all.sh <scratch dir>      Env: NTXN (default 30000, native), NOPS (default 3000, AXI), CPUS (default 3)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
NTXN=${NTXN:-30000}
NOPS=${NOPS:-3000}
export CPUS=${CPUS:-3}
fail=0
say() { echo "$@"; }

for c in mig_x64_native mig_x72_native mig_x64_axi mig_x72_axi mig_x64_x16part mig_x64_se mig_x64_dual mig_x72_rdimm mig_x72_quad; do
  python3 -I "$HERE/tools/mig/gen_shell.py" $c -o "$S/$c.sv" && python3 -I "$HERE/tools/mig/check_ports.py" "$S/$c.sv" $c || fail=1
done

build() { # <config> <tb> <dir> [defs]
  [ -x "$3/obj/Vtb" ] || timeout 3000 "$HERE/tools/mig/build.sh" "$1" "$2" "$3" "${@:4}" > "$3.build.log" 2>&1 || { say "BUILD FAILED $3 (see $3.build.log)"; fail=1; return 1; }
}
build mig_x64_native native "$S/n64"
build mig_x72_native native "$S/e72" -D ECC
build mig_x64_axi axi "$S/a64"
# an untrainable board: the read data of lane 5 is 1500 ps late (BAD_LANE)
build mig_x64_native native "$S/n64bad" -- -GBAD_LANE=5
# x16 components (four x16 parts, one bank group bit) and the single-ended system clock: simulated end to end
build mig_x64_x16part native "$S/x16"
build mig_x64_se native "$S/se"
# ranks (PG150: one cs_n / cke / odt per rank): two UDIMM slots, a dual-rank RDIMM with ECC (DDR4-1866, 1071 ps); the four-rank option of the IP
# (mig_x72_quad, two LRDIMM slots) is x4 devices with 18 strobes and no data mask: port-checked only, our PHY has nine x8 byte lanes; four ranks are
# simulated at the pins (tools/ddr4/run_all.sh -R 4) and in the Rust benches
build mig_x64_dual native "$S/d64" -D NRANK=2 -D CKW=2 -D TCKPS=1071
build mig_x72_rdimm native "$S/r72" -D ECC -D NRANK=2 -D CKW=1 -D TCKPS=1071
# the DQ data eye (docs/design/ddr4-mig.md, training): x8 components with the Rx mask / read window of crates/ddr4/src/eye.rs on a board with per bit skew,
# DDR4-2400 and DDR4-3200; the PHY trains every bit (+DDR4_NOBIT: the lane level stages only, the negative run)
build mig_x64_native native "$S/n24" -D EYEBRD -D TCKPS=833 -D G2400
build mig_x64_native native "$S/n32" -D EYEBRD -D TCKPS=625 -D G3200

run() { # <label> <dir> <expected PASS prefix> <args...> ; prints the summary and sets $LAST_WALL / $LAST_CYC
  local label=$1 d=$2 pass=$3; shift 3
  local t0 t1
  t0=$(date +%s.%N)
  timeout 3000 taskset -c "$CPUS" "$d/obj/Vtb" "$@" > "$d.run.log" 2>&1
  t1=$(date +%s.%N)
  LAST_WALL=$(echo "$t1 - $t0" | bc)
  LAST_CYC=$(grep -m1 -o "[0-9]* ui cycles" "$d.run.log")
  local p dv fv mv
  p=$(grep -m1 "^$pass PASS" "$d.run.log"); dv=$(grep -m1 '^DDR4 VIOLATIONS:' "$d.run.log"); fv=$(grep -m1 '^DFI VIOLATIONS:' "$d.run.log"); mv=$(grep -m1 '^MIG VIOLATIONS:' "$d.run.log")
  if [ -n "$p" ] && [ "$dv" = "DDR4 VIOLATIONS: 0" ] && [ "$fv" = "DFI VIOLATIONS: 0" ] && [ "$mv" = "MIG VIOLATIONS: 0" ]; then
    # the DFI monitor must have seen real traffic (a monitor that never ran would also print 0 violations)
    local st cm we re
    st=$(grep -m1 '^DFI STATS' "$d.run.log")
    cm=$(echo "$st" | sed -n 's/.* \([0-9]*\) commands.*/\1/p'); we=$(echo "$st" | sed -n 's/.* \([0-9]*\) wrdata_en.*/\1/p'); re=$(echo "$st" | sed -n 's/.* \([0-9]*\) rddata_en.*/\1/p')
    if [ "${cm:-0}" -gt 100 ] && [ "${we:-0}" -gt 100 ] && [ "${re:-0}" -gt 100 ]; then
      say "$label: $p; $dv; $fv ($cm commands, $we wrdata_en, $re rddata_en phases monitored); $mv; wall ${LAST_WALL}s"
    else
      say "$label: FAILED: the DFI monitor saw no traffic ($st)"; fail=1
    fi
  else
    say "$label: FAILED: ${p:-no PASS line}; $dv; $fv; $mv (see $d.run.log)"; fail=1
  fi
}

say "== traffic"
for pair in "n24 MIG: +NTXN=$((NTXN / 3))" "n32 MIG: +NTXN=$((NTXN / 3))" "n64 MIG: +NTXN=$NTXN" "e72 MIG: +NTXN=$((NTXN / 3))" "a64 AXI: +NOPS=$NOPS +DDR4_UNINIT=zero" "x16 MIG: +NTXN=$((NTXN / 3)) +DDR4_UNINIT=zero" "se MIG: +NTXN=$((NTXN / 3))" "d64 MIG: +NTXN=$((NTXN / 3)) +DDR4_UNINIT=zero" "r72 MIG: +NTXN=$((NTXN / 6)) +DDR4_UNINIT=zero"; do
  set -- $pair; d=$S/$1; pass=$2; shift 2
  [ -x "$d/obj/Vtb" ] || continue
  run "$(basename $d) composed" "$d" "$pass" "$@"; wc=$LAST_WALL; cc=$LAST_CYC
  cp "$d.run.log" "$d.composed.log"
  run "$(basename $d) fast    " "$d" "$pass" "$@" +DDR4_PATH=fast; wf=$LAST_WALL; cf=$LAST_CYC
  # the pin-level PHY calibrates (a few hundred memory clocks of write leveling and MPR reads) before init_calib_complete, the DFI-level memory answers
  # the leveling enables at once: the traffic itself takes the same number of ui cycles, the composed run only starts later
  ncc=${cc%% *}; ncf=${cf%% *}
  [ -n "$ncc" ] && [ -n "$ncf" ] && [ $((ncc - ncf)) -ge 0 ] && [ $((ncc - ncf)) -le 40000 ] || { say "  composed ($cc) and fast ($cf) disagree on the cycle count by more than the calibration time"; fail=1; }
  say "  speed: composed ${wc}s, fast ${wf}s, ratio $(echo "scale=1; $wc / $wf" | bc)x"
done

say "== training: the PHY's calibration engine against the board of the testbench (fly-by skew, read data trailing DQS); init_calib_complete only after it"
for d in n24 n32 n64 e72 x16 se d64 r72; do
  [ -f "$S/$d.composed.log" ] || continue
  nw=$(grep -c '^DDR4 CAL write leveling lane' "$S/$d.composed.log"); nr=$(grep -c '^DDR4 CAL read centring lane' "$S/$d.composed.log")
  if [ "$nw" -ge 8 ] && [ "$nr" -ge 8 ]; then say "$d: trained $nw write leveling / $nr read centring lines: $(grep -m1 '^DDR4 CAL write leveling lane 0' "$S/$d.composed.log" | cut -c1-150); $(grep -m1 '^DDR4 CAL read centring lane 0' "$S/$d.composed.log" | cut -c1-150)"; else say "$d: NO training lines ($nw / $nr)"; fail=1; fi
done
say "== per bit training: the trained delays and VrefDQ of the eye testbenches (DDR4-2400 / DDR4-3200), untrained negatives (+DDR4_NOBIT)"
for d in n24 n32; do
  [ -f "$S/$d.composed.log" ] || continue
  rd=$(grep -c '^DDR4 CAL read DQ deskew rank 0 lane' "$S/$d.composed.log"); wr=$(grep -c '^DDR4 CAL write DQ deskew (at the trained VrefDQ) rank 0 lane' "$S/$d.composed.log"); dm=$(grep -c '^DDR4 CAL write DM_n deskew rank 0 lane' "$S/$d.composed.log")
  vr=$(grep -m1 '^DDR4 CAL VrefDQ rank 0' "$S/$d.composed.log"); sw=$(grep -m1 '^DDR4 EYE-SWEEP-HITS' "$S/$d.composed.log" | sed 's/ (.*//')
  if [ "$rd" -ge 8 ] && [ "$wr" -ge 8 ] && [ "$dm" -ge 8 ] && [ -n "$vr" ] && grep -q '^DDR4 CAL rank 0: trained and verified' "$S/$d.composed.log"; then
    say "$d: per bit trained ($rd read / $wr write / $dm DM_n lines), $vr; $sw"
    say "  $(grep -m1 '^DDR4 CAL read DQ deskew rank 0 lane 0' "$S/$d.composed.log" | cut -c1-230)"
    say "  $(grep -m1 '^DDR4 CAL write DQ deskew (at the trained VrefDQ) rank 0 lane 0' "$S/$d.composed.log" | cut -c1-230)"
    [ "${sw#DDR4 EYE-SWEEP-HITS: }" -gt 0 ] || { say "$d: the sweeps probed nothing beyond the windows?"; fail=1; }
  else say "$d: per bit training lines MISSING ($rd / $wr / $dm)"; fail=1; fi
  if [ -x "$S/$d/obj/Vtb" ]; then
    timeout 3000 taskset -c "$CPUS" "$S/$d/obj/Vtb" +NTXN=2000 +DDR4_NOBIT > "$S/$d.nobit.log" 2>&1
    nv=$(grep -c 'DDR4 TdIVW violated' "$S/$d.nobit.log"); vl=$(grep -m1 '^DDR4 VIOLATIONS:' "$S/$d.nobit.log")
    if grep -q '^MIG: FAIL' "$S/$d.nobit.log" && ! grep -q '^MIG: PASS' "$S/$d.nobit.log" && [ "$nv" -gt 0 ]; then
      say "$d untrained (+DDR4_NOBIT): $(grep -m1 '^MIG: FAIL' "$S/$d.nobit.log" | cut -c1-120); $vl, TdIVW lines printed: $nv"
    else say "$d untrained: did not fail as it must ($(grep -m1 '^MIG:' "$S/$d.nobit.log"); $vl; TdIVW lines $nv; see $S/$d.nobit.log)"; fail=1; fi
  fi
done
if [ -x "$S/n64bad/obj/Vtb" ]; then
  timeout 900 taskset -c "$CPUS" "$S/n64bad/obj/Vtb" +NTXN=500 > "$S/n64bad.run.log" 2>&1
  if grep -q '^DDR4 CAL FAIL: RD-GATE lane 5' "$S/n64bad.run.log" && ! grep -q '^MIG: PASS' "$S/n64bad.run.log"; then say "untrainable board: $(grep -m1 '^DDR4 CAL FAIL' "$S/n64bad.run.log" | cut -c1-200)"; else say "untrainable board: NO named calibration failure (see $S/n64bad.run.log)"; fail=1; fi
fi

say "== controller timing bugs (+MIG_NEG): the device checker must name the rule"
RULES=(tRCD tRP tRAS tRRD_L tCCD_L tWTR_L tRFC tFAW tWR tRTP)
if [ -x "$S/n64/obj/Vtb" ]; then
  for i in 1 2 3 4 5 6 7 8 9 10; do
    r=${RULES[$((i - 1))]}
    timeout 900 taskset -c "$CPUS" "$S/n64/obj/Vtb" +NTXN=4000 +MIG_NEG=$i > "$S/n64.neg$i.log" 2>&1
    got=$(grep -o 'DDR4 [A-Za-z_0-9]* violated' "$S/n64.neg$i.log" | awk '{print $2}' | sort -u | tr '\n' ' ')
    if [ "$got" = "$r " ]; then say "NEG $i $r: device reported exactly $got"; else say "NEG $i $r: WRONG rule set '$got'"; fail=1; fi
  done
fi

say "== ranks: one step too little between ranks / no termination of the other ranks (+MIG_NEG): the rank monitor must name the rule"
if [ -x "$S/d64/obj/Vtb" ]; then
  for pair in "11 RANK_BUS (RD->RD)" "12 RANK_BUS (WR->RD)" "14 RANK_ODT (no ODT on the other rank)"; do
    set -- $pair; n=$1; rule=$2
    timeout 900 taskset -c "$CPUS" "$S/d64/obj/Vtb" +NTXN=3000 +MIG_NEG=$n +DDR4_UNINIT=zero > "$S/d64.neg$n.log" 2>&1
    got=$(grep -o 'DDR4 [A-Za-z_0-9]* violated' "$S/d64.neg$n.log" | awk '{print $2}' | sort -u | tr '\n' ' ')
    if [ "$got" = "$rule " ]; then say "RANK NEG $n $rule: reported exactly $got($(grep -c "$rule violated" "$S/d64.neg$n.log") lines)"; else say "RANK NEG $n $rule: WRONG rule set '$got'"; fail=1; fi
  done
fi

say "== application protocol misuse (+MISUSE): the MIG rule must be reported"
IDS=(MIG-CMD-2 MIG-CMD-1 MIG-WR-1 MIG-WR-2 MIG-X-1)
if [ -x "$S/n64/obj/Vtb" ]; then
  for i in 1 2 3 4 5; do
    id=${IDS[$((i - 1))]}
    timeout 900 taskset -c "$CPUS" "$S/n64/obj/Vtb" +NTXN=2000 +MISUSE=$i +DDR4_PATH=fast > "$S/n64.misuse$i.log" 2>&1
    if grep -q "MIG VIOLATION .* $id violated" "$S/n64.misuse$i.log"; then say "MISUSE $i: $id reported"; else say "MISUSE $i: $id NOT reported"; fail=1; fi
  done
fi
say "== AXI4 slave: X on control inputs (+MISUSE): MIG-X-2 must be reported; X write data is carried (+XDATA)"
if [ -x "$S/a64/obj/Vtb" ]; then
  NAMES_AXI=(arvalid awaddr wstrb bready rready)
  for i in 1 2 3 4 5; do
    timeout 900 taskset -c "$CPUS" "$S/a64/obj/Vtb" +NOPS=300 +MISUSE=$i +DDR4_UNINIT=zero +DDR4_PATH=fast > "$S/a64.misuse$i.log" 2>&1
    if grep -q "MIG VIOLATION .* MIG-X-2 violated" "$S/a64.misuse$i.log" && grep -q "AXI: MISUSE run $i finished" "$S/a64.misuse$i.log" && ! grep -q "AXI: PASS" "$S/a64.misuse$i.log"; then
      say "AXI MISUSE $i (X on ${NAMES_AXI[$((i - 1))]}): MIG-X-2 reported"
    else
      say "AXI MISUSE $i (X on ${NAMES_AXI[$((i - 1))]}): MIG-X-2 NOT reported (see $S/a64.misuse$i.log)"; fail=1
    fi
  done
  # X write data is carried: the byte model (four-state, compared with !==) reads it back as X on both paths, and on the composed path the
  # DRAM device model reports its own rule DD4 ("DDR4 X(write data)") for the X it sees on DQ: the unknowns reached the pins, not 0s
  timeout 900 taskset -c "$CPUS" "$S/a64/obj/Vtb" +NOPS=300 +XDATA=1 +DDR4_UNINIT=zero +DDR4_PATH=fast > "$S/a64.xdata.fast.log" 2>&1
  if grep -q "^AXI: PASS.* [1-9][0-9]* unknown bytes read back as X" "$S/a64.xdata.fast.log" && grep -q "^MIG VIOLATIONS: 0" "$S/a64.xdata.fast.log"; then say "AXI XDATA fast: X write data read back as X: $(grep -m1 '^AXI: PASS' "$S/a64.xdata.fast.log")"; else say "AXI XDATA fast: FAILED (see $S/a64.xdata.fast.log)"; fail=1; fi
  timeout 900 taskset -c "$CPUS" "$S/a64/obj/Vtb" +NOPS=300 +XDATA=1 +DDR4_UNINIT=zero > "$S/a64.xdata.composed.log" 2>&1
  if grep -q "^AXI: PASS.* [1-9][0-9]* unknown bytes read back as X" "$S/a64.xdata.composed.log" && grep -q "^MIG VIOLATIONS: 0" "$S/a64.xdata.composed.log" && grep -q "DDR4 X(write data) violated" "$S/a64.xdata.composed.log"; then
    say "AXI XDATA composed: X reached the DRAM pins (device rule DD4: $(grep -c 'DDR4 X(write data) violated' "$S/a64.xdata.composed.log") lines) and read back as X: $(grep -m1 '^AXI: PASS' "$S/a64.xdata.composed.log")"
  else say "AXI XDATA composed: FAILED (see $S/a64.xdata.composed.log)"; fail=1; fi
fi
say "== attach-at-DFI shell driven by an independent DFI master (tb_dfi_master.sv: the SV reference controller behind a DFI adapter)"
[ -x "$S/dfim/obj/Vtb" ] || timeout 3000 "$HERE/tools/mig/build_dfim.sh" "$S/dfim" > "$S/dfim.build.log" 2>&1 || { say "BUILD FAILED dfim (see $S/dfim.build.log)"; fail=1; }
if [ -x "$S/dfim/obj/Vtb" ]; then
  for mode in composed fast; do
    extra=""; [ $mode = fast ] && extra="+DDR4_PATH=fast"
    timeout 3000 taskset -c "$CPUS" "$S/dfim/obj/Vtb" $extra +NTXN=${DFIM_NTXN:-2000} > "$S/dfim.$mode.log" 2>&1
    p=$(grep -m1 '^DFIM: PASS' "$S/dfim.$mode.log"); dv=$(grep -m1 '^DDR4 VIOLATIONS:' "$S/dfim.$mode.log"); fv=$(grep -m1 '^DFI VIOLATIONS:' "$S/dfim.$mode.log")
    st=$(grep -m1 '^DFI STATS' "$S/dfim.$mode.log"); cm=$(echo "$st" | sed -n 's/.* \([0-9]*\) commands.*/\1/p')
    if [ -n "$p" ] && [ "$fv" = "DFI VIOLATIONS: 0" ] && { [ "$mode" = fast ] || [ "$dv" = "DDR4 VIOLATIONS: 0" ]; } && [ "${cm:-0}" -gt 100 ]; then say "DFI master $mode: $p; $dv; $fv ($cm commands monitored)"; else say "DFI master $mode: FAILED: ${p:-no PASS}; $dv; $fv (see $S/dfim.$mode.log)"; fail=1; fi
  done
  for pair in "1 DFI-WR-1" "2 DFI-RD-3" "3 DFI-WR-4" "4 DFI-X-1"; do
    set -- $pair
    # (a fault run may leave the controller waiting for data that never comes: the monitor has named the rule long before the bound)
    timeout 120 taskset -c "$CPUS" "$S/dfim/obj/Vtb" +DDR4_PATH=fast +NTXN=600 +FAULT=$1 > "$S/dfim.fault$1.log" 2>&1
    if grep -q "DFI VIOLATION .* $2 violated" "$S/dfim.fault$1.log"; then say "DFI master FAULT $1: $2 reported ($(grep -c 'DFI VIOLATION' "$S/dfim.fault$1.log") lines)"; else say "DFI master FAULT $1: $2 NOT reported"; fail=1; fi
  done
fi

say "== DFI protocol faults injected by the controller (+MIG_DFI_FAULT): the DFI monitor must name the rule"
if [ -x "$S/n64/obj/Vtb" ]; then
  for pair in "1 DFI-WR-1" "2 DFI-RD-3"; do
    set -- $pair
    timeout 900 taskset -c "$CPUS" "$S/n64/obj/Vtb" +NTXN=1500 +MIG_DFI_FAULT=$1 +DDR4_PATH=fast > "$S/n64.dfifault$1.log" 2>&1
    if grep -q "DFI VIOLATION .* $2 violated" "$S/n64.dfifault$1.log"; then say "DFI FAULT $1: $2 reported ($(grep -c 'DFI VIOLATION' "$S/n64.dfifault$1.log") lines)"; else say "DFI FAULT $1: $2 NOT reported"; fail=1; fi
  done
fi
[ $fail = 0 ] && say "ALL PASS" || say "SOME FAILED"
exit $fail
