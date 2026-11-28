#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E gate of the MIG-shaped DDR4 shell under Carcilator.
#   1. port re-check of the six generated shells against docs/ref/mig_ddr4_ports.json
#   2. build native x64, native x72 (ECC) and AXI x64 testbenches (tools/mig/build.sh)
#   3. each run composed (pins + the DDR4 device models, timing checker on) and fast (+DDR4_PATH=fast): PASS, 0 device / DFI / MIG
#      violations; composed and fast must report the same traffic and the same number of ui cycles; wall times
#   4. controller timing bugs +MIG_NEG=1..10: the device checker must report exactly that rule
#   5. application protocol misuse +MISUSE=1..5: the MIG-* rule must be reported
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

for c in mig_x64_native mig_x72_native mig_x64_axi mig_x72_axi mig_x64_x16part mig_x64_se; do
  python3 -I "$HERE/tools/mig/gen_shell.py" $c -o "$S/$c.sv" && python3 -I "$HERE/tools/mig/check_ports.py" "$S/$c.sv" $c || fail=1
done

build() { # <config> <tb> <dir> [defs]
  [ -x "$3/obj/Vtb" ] || timeout 3000 "$HERE/tools/mig/build.sh" "$1" "$2" "$3" "${@:4}" > "$3.build.log" 2>&1 || { say "BUILD FAILED $3 (see $3.build.log)"; fail=1; return 1; }
}
build mig_x64_native native "$S/n64"
build mig_x72_native native "$S/e72" -D ECC
build mig_x64_axi axi "$S/a64"

run() { # <label> <dir> <expected PASS prefix> <args...> ; prints the summary and sets $LAST_WALL / $LAST_CYC
  local label=$1 d=$2 pass=$3; shift 3
  local t0 t1
  t0=$(date +%s.%N)
  timeout 3000 taskset -c "$CPUS" "$d/obj/Vtb" "$@" > "$d.run.log" 2>&1
  t1=$(date +%s.%N)
  LAST_WALL=$(echo "$t1 - $t0" | bc)
  LAST_CYC=$(grep -m1 -o "[0-9]* ui cycles" "$d.run.log")
  local p dv fv mv
  p=$(grep -m1 "^$pass" "$d.run.log"); dv=$(grep -m1 '^DDR4 VIOLATIONS:' "$d.run.log"); fv=$(grep -m1 '^DFI VIOLATIONS:' "$d.run.log"); mv=$(grep -m1 '^MIG VIOLATIONS:' "$d.run.log")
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
for pair in "n64 MIG: +NTXN=$NTXN" "e72 MIG: +NTXN=$((NTXN / 3))" "a64 AXI: +NOPS=$NOPS +DDR4_UNINIT=zero"; do
  set -- $pair; d=$S/$1; pass=$2; shift 2
  [ -x "$d/obj/Vtb" ] || continue
  run "$(basename $d) composed" "$d" "$pass" "$@"; wc=$LAST_WALL; cc=$LAST_CYC
  run "$(basename $d) fast    " "$d" "$pass" "$@" +DDR4_PATH=fast; wf=$LAST_WALL; cf=$LAST_CYC
  [ "$cc" = "$cf" ] || { say "  composed ($cc) and fast ($cf) disagree on the cycle count"; fail=1; }
  say "  speed: composed ${wc}s, fast ${wf}s, ratio $(echo "scale=1; $wc / $wf" | bc)x"
done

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
