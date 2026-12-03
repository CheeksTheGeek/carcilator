#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-DDR2 gate under Carcilator. For every (width, speed bin, burst length, additive latency, burst type, density) of the matrix one model is
# built (tools/ddr2/build.sh) and run with the reference controller (initialization with EMR(2) / EMR(3) / DLL / OCD calibration, random BL4 / BL8
# traffic with a scoreboard, DM, auto precharge, additive latency, ODT around writes, refresh, precharge / active power down, self refresh).
# Every run must print `DDR2: PASS (...)` and `DDR2 VIOLATIONS: 0`. Then the negative runs: one deliberate one-step violation per rule
# (+NEG=<n> of one already built model) must report exactly its rule (a timeout or a missing violation is a failure).
# Usage: tools/ddr2/run_all.sh <scratch dir> [matrix entries <width>:<bin>:<bl>:<al>:<interleave>:<density Mb> ...]
# Env: NTXN (random transactions, default 3000), PD_EVERY (default 300), SR_EVERY (default 500), NEG_MODEL (matrix entry of the negative runs,
#      default 8:DDR2-800E:4:0:0:1024), SKIP_NEG=1, NEG_ONLY=1, RUN_TIMEOUT (s, default 900), RUN_AS (address-space cap of every simulation run in
#      bytes, default 8 GiB), CPUS (taskset list, default 1-15,17-31).
#      LONG=1: also a soak run of every built model (+NTXN=${LONG_NTXN:-300000}, LONG_TIMEOUT s default 14400) that must PASS with VIOLATIONS: 0,
#      and a +REFPD=1 / +REFPD=2 run (power down / self refresh straight after a refresh).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
MATRIX=${*:-"4:DDR2-800E:4:0:0:1024 8:DDR2-400B:4:0:0:512 8:DDR2-533B:8:0:0:1024 8:DDR2-667C:4:2:1:1024 8:DDR2-800C:8:3:0:2048 8:DDR2-800D:4:1:0:1024 8:DDR2-800E:8:0:1:1024 16:DDR2-667D:4:0:0:1024 16:DDR2-800D:8:5:0:2048 16:DDR2-800E:4:4:1:256"}
NTXN=${NTXN:-3000}
PD_EVERY=${PD_EVERY:-300}
SR_EVERY=${SR_EVERY:-500}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
RUN_AS=${RUN_AS:-8589934592}
CPUS=${CPUS:-1-15,17-31}
NEG_MODEL=${NEG_MODEL:-8:DDR2-800E:4:0:0:1024}
# negative runs: <+NEG number> <rule name exactly as printed before " violated">
NEG_TABLE=${NEG_TABLE:-"1 tRCD
2 tRP
3 tRAS
4 tRRD
5 tFAW
6 tCCD
7 tWTR
8 tWR
9 tRTP
10 tRFC
11 tMRD
12 tXSNR
13 tXP
14 tDAL
15 tRPA
16 tCKE
17 tXARD
18 tDLLK
19 tANPD
20 tAXPD
21 ODT(self refresh)
22 tMOD
23 SRX(extra REF)
24 PD(busy)
25 SR(banks idle)
26 tREFI(postpone)
27 OCD(usage)
28 MR(reserved)
29 tDQSS
30 tWPRE
31 tWPST
32 tDS
33 tDH
34 tRAS(max)"}
fail=0

key() { # width bin bl al il dens -> directory name
  local w=$1 b=${2#DDR2-} bl=$3 al=$4 il=$5 d=$6
  echo "x${w}_${b}_bl${bl}_al${al}_il${il}_d${d}"
}

build() {
  local d=$1; shift
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  timeout 3000 "$HERE/tools/ddr2/build.sh" "$1" "$2" "$d" -b "$3" -A "$4" -I "$5" -d "$6" -G NTXN=$NTXN -G PD_EVERY=$PD_EVERY -G SR_EVERY=$SR_EVERY > "$d.build.log" 2>&1
}

simrun() { # log, plusargs...
  local log=$1 d=$2; shift 2
  timeout "$RUN_TIMEOUT" taskset -c "$CPUS" prlimit --as="$RUN_AS" -- "$d/obj/Vtb" "$@" > "$log" 2>&1
}

run_pass() {
  local label=$1 d=$2 pass viol
  simrun "$d.run.log" "$d" ${3:-}
  pass=$(grep -m1 '^DDR2: PASS' "$d.run.log")
  viol=$(grep -m1 '^DDR2 VIOLATIONS:' "$d.run.log")
  if [ -n "$pass" ] && [ "$viol" = "DDR2 VIOLATIONS: 0" ]; then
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
  rules=$(sed -n 's/.*DDR2 VIOLATION \[[^]]*\] DDR2 \(.*\) violated at [0-9]* ps.*/\1/p' "$d.neg$n.log" | sort -u)
  if [ "$rules" = "$rule" ]; then
    echo "negative $label NEG=$n $rule: reported exactly $rules (device): $(grep -m1 'DDR2 VIOLATION' "$d.neg$n.log" | cut -c1-200)"
  else
    echo "negative $label NEG=$n $rule: WRONG rule set: '$(echo $rules)' (see $d.neg$n.log)"; fail=1
  fi
}

if [ "${NEG_ONLY:-0}" != 1 ]; then
  for m in $MATRIX; do
    IFS=: read -r w b bl al il dens <<< "$m"
    d=$S/$(key "$w" "$b" "$bl" "$al" "$il" "$dens")
    if ! build "$d" "$w" "$b" "$bl" "$al" "$il" "$dens"; then echo "x$w $b: BUILD FAILED (see $d.build.log)"; fail=1; continue; fi
    run_pass "x$w $b BL$bl AL$al IL$il ${dens}Mb" "$d"
    if [ "${LONG:-0}" = 1 ]; then
      run_pass "x$w $b REFPD=1" "$d" "+REFPD=1 +NTXN=400"
      run_pass "x$w $b REFPD=2" "$d" "+REFPD=2 +NTXN=400"
      run_long "x$w $b" "$d"
    fi
  done
fi
if [ "${SKIP_NEG:-0}" != 1 ]; then
  IFS=: read -r w b bl al il dens <<< "$NEG_MODEL"
  d=$S/$(key "$w" "$b" "$bl" "$al" "$il" "$dens")
  if build "$d" "$w" "$b" "$bl" "$al" "$il" "$dens"; then
    while read -r n rule; do
      [ -z "$n" ] && continue
      run_neg "controller" "$d" "$n" "$rule"
    done <<< "$NEG_TABLE"
  else echo "negative controller runs: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
exit $fail
