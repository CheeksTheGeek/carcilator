#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-HBM2 gate under Carcilator. One model is built per configuration (tools/hbm2/build.sh) and run with the random-traffic reference controller:
# both channel modes (pseudo channel and legacy), BL2 / BL4, bank groups on / off, several speed bins, a 15-bit-row organisation (R6 / C8), all-bank
# and single-bank refresh, power-down, self refresh, mode register writes, CA parity. Every run must print `HBM2: PASS (...)` and
# `HBM2 VIOLATIONS: 0`, and the errors the device detected must equal the number the controller injected (0).
# Then the negative runs: for every +NEG id of docs/ref/hbm2/rules.toml (tools/hbm2/negs.py list) one directed program issues ONE command one
# clock before the limit of that rule; the run must report exactly that rule (plus the declared shadow of the same event). The ids are applied in
# every configuration the rule exists in. A bogus id must be rejected by the gate (negs.py check) and a negative run with a rule that does not
# occur must FAIL the comparison (both are run and must fail).
# Usage: tools/hbm2/run_all.sh <scratch dir>
# The loopback testbench (rtl/hbm2_ref_ctrl/tb_hbm2_lb.sv: DWORD / AWORD loopback modes, MISR_MASK, the IEEE 1500 instructions; NEG 301-306) is built as the `pc20_lb` and `pc20_lbpl` configurations.
# Env: NTXN (1500), NEG_NTXN (100), RUN_TIMEOUT (s, 900), SKIP_NEG=1, SKIP_PASS=1, ONLY=<config name list>, CPUS.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
NTXN=${NTXN:-1500}
NEG_NTXN=${NEG_NTXN:-100}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-15,17-31}
BASE=(-o "tRC=56000")
COMMON=(-G NTXN=$NTXN -G PD_EVERY=7 -G SR_EVERY=${SR_EVERY:-41} -G MRS_EVERY=9)
fail=0

# name|grade|build args|neg configuration class
CONFIGS=(
  "pc20|20|-m pc|pc"
  "pc16|16|-m pc|"
  "pc24|24|-m pc|"
  "pc28_8gb|28|-m pc -O 4|"
  "pc32|32|-m pc|"
  "pc36|36|-m pc|"
  "pc20_capar|20|-m pc -f --capar|"
  "lg16|16|-m legacy|legacy"
  "lg10|10|-m legacy -f --nobg_--bl_4|nobg"
  "pc20_faw|20|-m pc -o tRC=56000;tRRDS=2000;tRRDL=3000|faw"
  "pc20_port|20|-m pc -f --dbi-w_0_--dbi-r_0 -G PORT=1 -G HP=12000 -G INIT3_PS=120000000|port"
  "pc20_port3|20|-m pc -f --dbi-w_0_--dbi-r_0 -G PORT=3 -G HP=12000 -G INIT3_PS=150000000|"
  "pc20_lb|20|-m pc -T rtl/hbm2_ref_ctrl/tb_hbm2_lb.sv|lb"
  "pc20_lbpl|20|-m pc -f --dqpar-w_--pl_2 -T rtl/hbm2_ref_ctrl/tb_hbm2_lb.sv|lblp"
)

build() {
  local name=$1 grade=$2 args=$3 d=$S/$1
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  local a=() o="tRC=56000"
  # args: split on spaces; `-f` takes one word with `_` for spaces; `-o` replaces the default override string
  set -- $args
  while [ $# -gt 0 ]; do
    case "$1" in
      -f) a+=(-f "$(echo "$2" | tr '_' ' ')"); shift 2 ;;
      -o) o=$2; shift 2 ;;
      *) a+=("$1"); shift ;;
    esac
  done
  # the loopback testbench (-T) has no random traffic parameters
  local common=("${COMMON[@]}")
  [[ " ${a[*]} " == *" -T "* ]] && common=()
  CPUS=$CPUS timeout 3000 "$HERE/tools/hbm2/build.sh" "$grade" "$d" "${a[@]}" -o "$o" "${common[@]}" > "$d.build.log" 2>&1
}

run_pass() {
  local label=$1 d=$2 pass viol det exp
  timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" > "$d.run.log" 2>&1
  pass=$(grep -m1 '^HBM2: PASS' "$d.run.log")
  viol=$(grep -m1 '^HBM2 VIOLATIONS:' "$d.run.log")
  det=$(grep -m1 '^HBM2 DEVICE-DETECTED:' "$d.run.log" | sed 's/^HBM2 DEVICE-DETECTED: //')
  exp=$(grep -m1 '^HBM2 BFM EXPECTED-DETECTIONS:' "$d.run.log" | sed 's/^HBM2 BFM EXPECTED-DETECTIONS: //')
  if [ -n "$pass" ] && [ "$viol" = "HBM2 VIOLATIONS: 0" ] && [ "$det" = "$exp" ]; then
    echo "$label: $pass; $viol; detected errors == injected ($det)"
  else
    echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line}; detected '$det' injected '$exp' (see $d.run.log)"; fail=1
  fi
}

# shadows of the same event (rules the model must report together with the rule under test)
declare -A SHADOW=( [tCKE]="tPD" )

# run_neg <label> <dir> <id> <expected rule list, space separated>; returns 0 when the reported rule set equals the expected one
run_neg() {
  local label=$1 d=$2 n=$3 want=$4 rules n_viol
  timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" +NEG=$n +NTXN=$NEG_NTXN > "$d.neg$n.log" 2>&1
  rules=$(grep -o 'HBM2 [A-Za-z_0-9]* violated' "$d.neg$n.log" | sort -u | awk '{print $2}' | sort | tr '\n' ' ')
  want=$(echo $want | tr ' ' '\n' | sort | tr '\n' ' ')
  n_viol=$(grep -c 'HBM2 [A-Za-z_0-9]* violated' "$d.neg$n.log")
  if [ -n "$rules" ] && [ "$rules" = "$want" ]; then
    echo "negative $label NEG=$n: reported exactly {${rules% }} ($n_viol reports): $(grep -m1 'HBM2 VIOLATION' "$d.neg$n.log" | cut -c1-170)"
    return 0
  fi
  echo "negative $label NEG=$n: WRONG rule set: got '{${rules% }}' want '{${want% }}' (see $d.neg$n.log)"
  return 1
}

if [ "${SKIP_PASS:-0}" != 1 ]; then
  for cfg in "${CONFIGS[@]}"; do
    IFS='|' read -r name grade args cls <<< "$cfg"
    if [ -n "${ONLY:-}" ] && [[ " $ONLY " != *" $name "* ]]; then continue; fi
    # pc20_lbpl exists only for the LB(PL) negative (its passing scenarios use Register mode, which PL 2 forbids)
    [ "$name" = pc20_lbpl ] && continue
    if ! build "$name" "$grade" "$args"; then echo "$name: BUILD FAILED (see $S/$name.build.log)"; fail=1; continue; fi
    run_pass "$name (grade $grade, $args)" "$S/$name"
  done
fi

if [ "${SKIP_NEG:-0}" != 1 ]; then
  nneg=0; nok=0
  # the gate rejects an id that is not in the registry, and a negative run whose expectation does not occur fails the comparison
  if python3 -I "$HERE/tools/hbm2/negs.py" check 999; then echo "bogus NEG id 999: ACCEPTED by negs.py (gate broken)"; fail=1; else echo "bogus NEG id 999: rejected by the gate (not in docs/ref/hbm2/rules.toml)"; fi
  for cfg in "${CONFIGS[@]}"; do
    IFS='|' read -r name grade args cls <<< "$cfg"
    [ -z "$cls" ] && continue
    if [ -n "${ONLY:-}" ] && [[ " $ONLY " != *" $name "* ]]; then continue; fi
    d=$S/$name
    if ! build "$name" "$grade" "$args"; then echo "negative $name: BUILD FAILED (see $S/$name.build.log)"; fail=1; continue; fi
    if [ "$cls" = pc ]; then
      if run_neg "$name (bogus id)" "$d" 999 "tRCDRD" > /dev/null; then echo "bogus NEG id 999 run: the comparison did NOT fail (gate broken)"; fail=1; else echo "bogus NEG id 999 run: comparison failed as required (no violation reported for an unknown id)"; fi
    fi
    while read -r n rule; do
      python3 -I "$HERE/tools/hbm2/negs.py" applies "$rule" "$cls" || continue
      want="$rule ${SHADOW[$rule]:-}"
      nneg=$((nneg + 1))
      if run_neg "$name $rule" "$d" "$n" "$want"; then nok=$((nok + 1)); else fail=1; fi
    done < <(python3 -I "$HERE/tools/hbm2/negs.py" list)
  done
  echo "negative runs: $nok / $nneg exact"
fi
exit $fail
