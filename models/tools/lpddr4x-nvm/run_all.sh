#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-LP4NVM gate under Carcilator. For every configuration of the matrix one model is built (tools/lpddr4x-nvm/build.sh) and run with the
# reference controller: power-up, SPI erase / program / BAR, mode registers, ZQ calibration, command bus training, RD DQ calibration, array reads of
# the read protocol through the scoreboard, power-down, temperature sensing, the BAR-violation interrupt. Every run must print
# `LPDDR4X-NVM: PASS (...)` and `LPDDR4X-NVM VIOLATIONS: 0`. Then the negative runs: one deliberate one-step violation per controller rule
# (+NEG=<n> of one already built model) must report exactly its rule (the `LPDDR4X-NVM RULE-COUNT` lines), no other. The negative table is
# neg_list.tsv (id, rule id, what the controller does); a bogus id must be rejected.
# Usage: tools/lpddr4x-nvm/run_all.sh <scratch dir>
# Env: CONFIGS ("proto:bl:density_mbit:rate ..."), NEG_CONFIG (default 1:16:256:3200), SKIP_NEG=1, NEG_ONLY=1, RUN_TIMEOUT (s, default 900), JOBS (default 4).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
CONFIGS=${CONFIGS:-"1:16:256:3200 1:16:256:533 1:16:256:4266 0:16:256:1600 1:32:256:3200 2:16:256:2133 3:16:256:3200 3:32:256:1066"}
NEG_CONFIG=${NEG_CONFIG:-1:16:256:3200}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
JOBS=${JOBS:-4}
NEGLIST=$HERE/tools/lpddr4x-nvm/neg_list.tsv
fail=0

build() {
  local d=$1 proto=$2 bl=$3 dens=$4 rate=$5
  [ -x "$d/obj/Vtb" ] && return 0
  timeout 3000 "$HERE/tools/lpddr4x-nvm/build.sh" "$proto" "$bl" "$dens" "$rate" "$d" > "$d.build.log" 2>&1
}

neg_one() {
  local d=$1 n=$2 want=$3 to=$4
  timeout "$to" taskset -c "$(( (n % 14) + 1 ))" "$d/obj/Vtb" +NEG="$n" > "$d.neg$n.log" 2>&1
  local got want_s
  got=$(grep '^LPDDR4X-NVM RULE-COUNT' "$d.neg$n.log" | sed 's/^LPDDR4X-NVM RULE-COUNT \[[^]]*\] //; s/: [0-9]*$//' | sort -u | paste -sd, -)
  want_s=$(echo "$want" | tr ',' '\n' | sort -u | paste -sd, -)
  if grep -q '^LPDDR4X-NVM NEG-UNKNOWN' "$d.neg$n.log"; then
    echo "NEG $n: FAILED: the controller has no such deliberate violation (see $d.neg$n.log)"
  elif [ "$got" = "$want_s" ]; then
    echo "NEG $n: reports exactly $got"
  else
    echo "NEG $n: FAILED: reported '$got', expected '$want_s' (see $d.neg$n.log)"
  fi
}
export -f neg_one

if [ -z "${NEG_ONLY:-}" ]; then
  for c in $CONFIGS; do
    IFS=: read -r proto bl dens rate <<< "$c"
    d="$S/p${proto}_bl${bl}_d${dens}_r${rate}"
    build "$d" "$proto" "$bl" "$dens" "$rate"
    timeout "$RUN_TIMEOUT" taskset -c 1-15,17-31 "$d/obj/Vtb" > "$d.run.log" 2>&1
    pass=$(grep -m1 '^LPDDR4X-NVM: PASS' "$d.run.log")
    viol=$(grep -m1 '^LPDDR4X-NVM VIOLATIONS:' "$d.run.log")
    if [ -n "$pass" ] && [ "$viol" = "LPDDR4X-NVM VIOLATIONS: 0" ]; then
      echo "protocol $proto BL$bl ${dens}Mb LPDDR4X-$rate: $pass; $viol"
    else
      echo "protocol $proto BL$bl ${dens}Mb LPDDR4X-$rate: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fail=1
    fi
  done
fi

if [ -z "${SKIP_NEG:-}" ]; then
  IFS=: read -r proto bl dens rate <<< "$NEG_CONFIG"
  d="$S/p${proto}_bl${bl}_d${dens}_r${rate}"
  build "$d" "$proto" "$bl" "$dens" "$rate"
  : > "$S/neg.results"
  grep -v '^#' "$NEGLIST" | awk -F'\t' '{print $1" "$2}' | xargs -P "$JOBS" -L1 bash -c 'neg_one "'"$d"'" "$0" "$1" "'"$RUN_TIMEOUT"'"' >> "$S/neg.results"
  sort -t' ' -k2,2n "$S/neg.results" | tee "$S/neg.sorted"
  grep -q FAILED "$S/neg.sorted" && fail=1
  # gate self-test: a bogus NEG id must be rejected by the controller, report no rule, and so fail an expectation naming a rule
  NEG_BOGUS=${NEG_BOGUS:-99}
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG="$NEG_BOGUS" > "$d.neg$NEG_BOGUS.log" 2>&1
  if grep -q '^LPDDR4X-NVM NEG-UNKNOWN' "$d.neg$NEG_BOGUS.log" && ! grep -q '^LPDDR4X-NVM RULE-COUNT' "$d.neg$NEG_BOGUS.log"; then
    echo "NEG $NEG_BOGUS (bogus id): rejected as expected"
  else
    echo "NEG $NEG_BOGUS (bogus id): FAILED: the gate accepted an id that does not exist (see $d.neg$NEG_BOGUS.log)"; fail=1
  fi
fi
[ $fail = 0 ] && echo "E2E-LP4NVM: ALL PASS" || echo "E2E-LP4NVM: FAILURES"
exit $fail
