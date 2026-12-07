#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-DDR1 gate under Carcilator. For every (width, speed bin, burst length, burst type, density, CAS latency) of the matrix one model is
# built (tools/ddr1/build.sh) and run with the reference controller (initialization with the DLL enable and reset, random BL2 / BL4 / BL8
# traffic with a scoreboard, DM, auto precharge, CL 2 / 2.5 / 3, read bursts truncated by a READ or a BURST TERMINATE, refresh, precharge / active power down, self refresh).
# Every run must print `DDR1: PASS (...)` and `DDR1 VIOLATIONS: 0`. Then the negative runs: one deliberate one-step violation per rule
# (+NEG=<n> of one already built model) must report exactly its rule (a timeout or a missing violation is a failure).
# Usage: tools/ddr1/run_all.sh <scratch dir> [matrix entries <width>:<bin>:<bl>:<interleave>:<density Mb>:<cl x2 or 0> ...]
# Env: NTXN (random transactions, default 3000), PD_EVERY (default 300), SR_EVERY (default 500), NEG_MODEL (matrix entry of the negative runs,
#      default 8:DDR400B:4:0:1024:0), SKIP_NEG=1, NEG_ONLY=1, RUN_TIMEOUT (s, default 900), RUN_AS (address-space cap of every simulation run in
#      bytes, default 8 GiB), CPUS (taskset list, default 1-15,17-31).
#      LONG=1: also a soak run of every built model (+NTXN=${LONG_NTXN:-300000}, LONG_TIMEOUT s default 14400) that must PASS with VIOLATIONS: 0,
#      and a +REFPD=1 / +REFPD=2 run (power down / self refresh straight after a refresh).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
MATRIX=${*:-"4:DDR400B:4:0:512:0 8:DDR400A:8:0:1024:5 8:DDR400B:4:1:1024:0 8:DDR400C:8:1:256:0 8:DDR333B:4:0:1024:5 8:DDR266A:2:0:512:4 8:DDR266B:8:0:1024:5 8:DDR200:4:0:128:5 16:DDR400B:8:0:1024:6 16:DDR333B:4:1:512:0"}
NTXN=${NTXN:-3000}
PD_EVERY=${PD_EVERY:-300}
SR_EVERY=${SR_EVERY:-500}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
RUN_AS=${RUN_AS:-8589934592}
CPUS=${CPUS:-1-15,17-31}
NEG_MODEL=${NEG_MODEL:-8:DDR400B:4:0:1024:0}
# negative runs: <+NEG number> <rule name exactly as printed before " violated">
NEG_TABLE=${NEG_TABLE:-"1 tRCD
2 tRP
3 tRAS
4 tRRD
5 tWTR
6 tWR
7 tRFC
8 tMRD
9 tXSNR
10 tDAL
11 tRAP
12 tDLLK
13 BST(usage)
14 tREFI(postpone)
15 SR(banks idle)
16 PD(busy)
17 MR(reserved)
18 tDQSS
19 tWPRES
20 tWPST
21 tDS
22 tDH
23 tRAS(max)"}
fail=0

key() { # width bin bl il dens cl -> directory name
  local w=$1 b=${2#DDR} bl=$3 il=$4 d=$5 c=$6
  echo "x${w}_${b}_bl${bl}_il${il}_d${d}_c${c}"
}

build() {
  local d=$1; shift
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  timeout 3000 "$HERE/tools/ddr1/build.sh" "$1" "$2" "$d" -b "$3" -I "$4" -d "$5" -c "$6" -G NTXN=$NTXN -G PD_EVERY=$PD_EVERY -G SR_EVERY=$SR_EVERY > "$d.build.log" 2>&1
}

simrun() { # log, plusargs...
  local log=$1 d=$2; shift 2
  timeout "$RUN_TIMEOUT" taskset -c "$CPUS" prlimit --as="$RUN_AS" -- "$d/obj/Vtb" "$@" > "$log" 2>&1
}

run_pass() {
  local label=$1 d=$2 pass viol
  simrun "$d.run.log" "$d" ${3:-}
  pass=$(grep -m1 '^DDR1: PASS' "$d.run.log")
  viol=$(grep -m1 '^DDR1 VIOLATIONS:' "$d.run.log")
  if [ -n "$pass" ] && [ "$viol" = "DDR1 VIOLATIONS: 0" ]; then
    echo "$label: $pass; $viol"
  else
    echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fail=1
  fi
}

run_long() {
  local label=$1 d=$2
  RUN_TIMEOUT=${LONG_TIMEOUT:-14400} run_pass "$label long" "$d" "+NTXN=${LONG_NTXN:-300000}"
}

run_neg() {
  local label=$1 d=$2 n=$3 rule=$4 rules
  simrun "$d.neg$n.log" "$d" +NEG=$n +NTXN=100
  rules=$(sed -n 's/.*DDR1 VIOLATION \[[^]]*\] DDR1 \(.*\) violated at [0-9]* ps.*/\1/p' "$d.neg$n.log" | sort -u)
  if [ "$rules" = "$rule" ]; then
    echo "negative $label NEG=$n $rule: reported exactly $rules (device): $(grep -m1 'DDR1 VIOLATION' "$d.neg$n.log" | cut -c1-200)"
  else
    echo "negative $label NEG=$n $rule: WRONG rule set: '$(echo $rules)' (see $d.neg$n.log)"; fail=1
  fi
}

if [ "${NEG_ONLY:-0}" != 1 ]; then
  for m in $MATRIX; do
    IFS=: read -r w b bl il dens cl <<< "$m"
    d=$S/$(key "$w" "$b" "$bl" "$il" "$dens" "$cl")
    if ! build "$d" "$w" "$b" "$bl" "$il" "$dens" "$cl"; then echo "x$w $b: BUILD FAILED (see $d.build.log)"; fail=1; continue; fi
    run_pass "x$w $b BL$bl IL$il ${dens}Mb CLx2=$cl" "$d"
    if [ "${LONG:-0}" = 1 ]; then
      run_pass "x$w $b REFPD=1" "$d" "+REFPD=1 +NTXN=400"
      run_pass "x$w $b REFPD=2" "$d" "+REFPD=2 +NTXN=400"
      run_long "x$w $b" "$d"
    fi
  done
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  IFS=: read -r w b bl il dens cl <<< "$NEG_MODEL"
  d=$S/$(key "$w" "$b" "$bl" "$il" "$dens" "$cl")
  if build "$d" "$w" "$b" "$bl" "$il" "$dens" "$cl"; then
    while read -r n rule; do
      [ -z "$n" ] && continue
      run_neg "controller" "$d" "$n" "$rule"
    done <<< "$NEG_TABLE"
  else echo "negative controller runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
exit $fail
