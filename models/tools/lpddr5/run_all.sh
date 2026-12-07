#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-LPDDR5 gate under Carcilator. For every configuration of the matrix one model is built (tools/lpddr5/build.sh) and run with the full test
# set (ZQ, WCK2CK leveling, CBT, RDC / FIFO, random traffic with the feature set of the row, power states, FSP switch): it must print `LPDDR5: PASS (...)`
# and `LPDDR5 VIOLATIONS: 0`. Then the negative runs: one deliberate one-step violation per controller rule (+NEG=<n> of one already built model) must
# report exactly its rule.
# Usage: tools/lpddr5/run_all.sh <scratch dir>
# Env: NTXN (random transactions, default 250), RUN_TIMEOUT (s, default 900), NEG_ONLY=1, SKIP_NEG=1, CONFIGS (override the matrix, ';' separated rows
#      of: label kind width grade tck ckr org density feat extra-build-args...).
#      LONG=1: also a soak run of every model (+SEED=7 +NTXN=${LONG_NTXN:-100000}, LONG_TIMEOUT s default 14400) and a refresh-only soak (TESTS bit 7 (0x80),
#      +REFSOAK=120 rounds ~470 us, which is where a refresh cadence behind tREFI shows); both must PASS with VIOLATIONS: 0.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
NTXN=${NTXN:-250}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
fail=0
# label kind width grade tck ckr org density feat [build args]   (the second operating point of the FSP switch: -2 tck ckr org)
DEFAULT_CONFIGS='l5_x16_6400_bg_dbi L5 16 6400 1250 4 BG 16 343 -2 2500 2 B16
l5_x16_6400_bg_ecc L5 16 6400 1250 4 BG 16 1fc -2 2500 2 B16
l5_x16_5500_bg_mwr L5 16 5500 1455 4 BG 16 3d3 -2 2500 2 B16 -G RFM_IMT=8
l5_x8_6400_bg L5 8 6400 1250 4 BG 8 1a8 -2 2500 2 B16
l5_x16_3200_b16 L5 16 6400 1250 2 B16 16 253 -2 2500 2 B16
l5_x16_6400_b8 L5 16 6400 1250 4 B8 16 3e0 -2 2500 2 B16
l5x_x16_8533_bg_ecc L5X 16 8533 938 4 BG 16 1bc -2 1875 2 B16
l5x_x16_7500_bg_dbi L5X 16 7500 1067 4 BG 16 3d3 -2 2134 2 B16 -G RFM_IMT=16
l5x_x16_2133_b16_to_8533 L5X 16 8533 1875 2 B16 16 343 -2 938 4 BG'
CONFIGS=${CONFIGS:-$DEFAULT_CONFIGS}
NEG_MODEL=l5_x16_6400_bg_dbi
NEG_COUNT=40

build() {
  local d=$1; shift
  [ -x "$d/obj/Vtb" ] && return 0
  mkdir -p "$d"
  timeout 3000 "$HERE/tools/lpddr5/build.sh" "$@" > "$d.build.log" 2>&1
}

if [ "${NEG_ONLY:-0}" != 1 ]; then
  echo "$CONFIGS" | while read -r label kind w grade tck ckr org dens feat rest; do
    [ -z "$label" ] && continue
    d=$S/$label
    # shellcheck disable=SC2086
    if ! build "$d" "$kind" "$w" "$grade" "$tck" "$ckr" "$org" "$d" -d "$dens" $rest; then echo "$label: BUILD FAILED (see $d.build.log)"; continue; fi
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NTXN="$NTXN" +TESTS=1d7f +FEAT="$feat" > "$d.run.log" 2>&1
    pass=$(grep -m1 '^LPDDR5: PASS' "$d.run.log")
    viol=$(grep -m1 '^LPDDR5 VIOLATIONS:' "$d.run.log")
    # the feature counters of the PASS line must be non-zero where the row enables the feature (FEAT bit 8 write data copy + write X, bit 9 read data copy; read data copy is off with read link ECC, bit 3)
    n='[0-9][0-9]*'; wdc=$n; wx=$n; rdc=$n
    [ $(( 0x$feat & 0x100 )) != 0 ] && { wdc='[1-9][0-9]*'; wx='[1-9][0-9]*'; }
    [ $(( 0x$feat & 0x200 )) != 0 ] && [ $(( 0x$feat & 0x8 )) = 0 ] && rdc='[1-9][0-9]*'
    if [ -n "$pass" ] && [ "$viol" = "LPDDR5 VIOLATIONS: 0" ] && grep -q "[1-9][0-9]* ODT checks ([1-9][0-9]* with the termination active), [1-9][0-9]* CBT mode 2 flows, $wdc write data copy hit groups, $wx write X writes, $rdc read data copy hit groups, [1-9][0-9]* WCK suspend flows" <<<"$pass"; then echo "$label: $pass; $viol"; else echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fi
    if [ "${LONG:-0}" = 1 ]; then
      for v in "refsoak:+TESTS=cf +NTXN=20 +REFSOAK=120 +FEAT=$feat:$RUN_TIMEOUT" "long:+SEED=7 +NTXN=${LONG_NTXN:-100000} +TESTS=7f +FEAT=$feat:${LONG_TIMEOUT:-14400}"; do
        n=${v%%:*}; r=${v#*:}; args=${r%:*}; to=${r##*:}
        # shellcheck disable=SC2086
        timeout "$to" "$d/obj/Vtb" $args > "$d.$n.log" 2>&1
        pass=$(grep -m1 '^LPDDR5: PASS' "$d.$n.log"); viol=$(grep -m1 '^LPDDR5 VIOLATIONS:' "$d.$n.log")
        if [ -n "$pass" ] && [ "$viol" = "LPDDR5 VIOLATIONS: 0" ]; then echo "$label $n: $pass; $viol"; else echo "$label $n: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.$n.log)"; fi
      done
    fi
  done | tee "$S/matrix.txt"
  grep -q FAILED "$S/matrix.txt" && fail=1
fi

if [ "${SKIP_NEG:-0}" != 1 ]; then
  d=$S/$NEG_MODEL
  if [ -x "$d/obj/Vtb" ]; then
    for n in $(seq 1 $NEG_COUNT); do
      timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG=$n > "$d.neg$n.log" 2>&1
      name=$(grep -o 'negative run [0-9]* ([A-Za-z_0-9]*)' "$d.neg$n.log" | sed 's/.*(//;s/)//')
      rules=$(grep -o 'LPDDR5 [A-Za-z_()0-9]* violated' "$d.neg$n.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
      if [ "$rules" = "$name " ]; then echo "negative NEG=$n $name: reported exactly $rules(device)"; else echo "negative NEG=$n $name: WRONG rule set '$rules'"; fail=1; fi
    done | tee "$S/neg.txt"
    grep -q WRONG "$S/neg.txt" && fail=1
  else
    echo "no model $d for the negative runs"; fail=1
  fi
fi
exit $fail
