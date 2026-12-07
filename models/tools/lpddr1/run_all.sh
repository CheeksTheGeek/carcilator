#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-LPDDR1 gate under Carcilator. For every configuration of the matrix one model is built (tools/lpddr1/build.sh) and run with the reference
# controller: initialization, random traffic (every start column, sequential and interleaved bursts of 2/4/8/16, data masks, auto precharge, burst terminate,
# read-to-read truncation, two banks interleaved) checked beat by beat against a scoreboard, mode register changes (burst length, type, CL, drive strength,
# PASR, TCSR), refresh (x0.25 at 90 degC), precharge and active power-down, self refresh with PASR/TCSR (with and without a stopped clock), deep power-down
# with re-initialization, clock stop, status register read. Every run must print `LPDDR1: PASS (...)` and `LPDDR1 VIOLATIONS: 0`. Then the negative
# runs: one deliberate one-step violation per controller rule (+NEG=<n> of one already built model) must report exactly its rule(s) (the `LPDDR1 RULE-COUNT`
# lines), no other; a bogus NEG id must be rejected.
# Usage: tools/lpddr1/run_all.sh <scratch dir>
# Env: CONFIGS ("width:density:grade:bin[:tck[:CL0[:BL0[:IO_1V2[:DQSS_D]]]]] ..."; grade 0..4 = LPDDR200..LPDDR400), NTXN (default 300), NEG_CONFIG (default 32:512:4:0), SKIP_NEG=1, NEG_ONLY=1, LONG=1 (also wait the 2 ms
#      of tTQ and check the TQ pin; builds its own model), RUN_TIMEOUT (s, default 1500).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
CONFIGS=${CONFIGS:-"32:512:4:0 16:512:4:1 32:1024:3:0 16:2048:2:1 16:64:0:0 32:128:1:0 16:256:2:0 32:2048:4:1:6000:2:8 16:1024:3:1:5400:4:16 32:256:2:0:7500:3:2 16:512:4:0::::1 32:512:3:0::::0:1349"}
NTXN=${NTXN:-300}
NEG_CONFIG=${NEG_CONFIG:-32:512:4:0}
NEG_1V2_CONFIG=${NEG_1V2_CONFIG:-16:512:4:0::::1}
RUN_TIMEOUT=${RUN_TIMEOUT:-1500}
# id:expected rules (comma separated, as printed by the component; `~` stands for a space)
NEG_RULES=${NEG_RULES:-"1:tRCD 2:tRP 3:tRAS 4:tRRD 5:tWR 6:tWTR 7:tRFC 8:tMRD 9:tXSR 10:tXP 11:tCKE 12:tREFI(max) 13:RD->WR 14:BST(use) 15:STATE 16:MR(reserved) 17:tMRD,tSRR 18:SR(entry) 19:PD(entry) 20:DPD(entry) 21:tDAL,tRP 23:AP(access) 24:MR(reserved) 25:tSR(min) 26:SRR(sequence) 27:tSRC 28:CKE(exit~command) 29:TCSR(range) 43:tDPD(exit) 44:tRAS(max),tREFI(max) 45:CK(stop) 46:CK(restart) 30:tIS 31:tIH 32:tDQSS 33:tDQSS 34:tDS 35:tDH 36:tWPRE 37:tWPST 38:tDQSH 39:tDQSL 40:tDSS 41:tDSH"}
fail=0

# model directory name of a config; build it once
dname() { echo "$S/$(echo "$1" | tr ':' '_')${LONG:+_long}"; }
build() {
  local c=$1 d
  d=$(dname "$c")
  [ -x "$d/obj/Vtb" ] && return 0
  IFS=: read -r w dens g b tck cl bl io dqss <<< "$c"
  local args=(-G NTXN="$NTXN")
  [ -n "${tck:-}" ] && args+=(-t "$tck")
  [ -n "${cl:-}" ] && args+=(-G CL0="$cl")
  [ -n "${bl:-}" ] && args+=(-G BL0="$bl")
  [ -n "${io:-}" ] && args+=(-G IO_1V2="$io")
  [ -n "${dqss:-}" ] && args+=(-G DQSS_D="$dqss")
  [ -n "${LONG:-}" ] && args+=(-G LONG=1)
  timeout 3000 "$HERE/tools/lpddr1/build.sh" "$w" "$dens" "$g" "$b" "$d" "${args[@]}" > "$d.build.log" 2>&1
}

if [ -z "${NEG_ONLY:-}" ]; then
  for c in $CONFIGS; do
    d=$(dname "$c")
    build "$c"
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" > "$d.run.log" 2>&1
    pass=$(grep -m1 '^LPDDR1: PASS' "$d.run.log")
    viol=$(grep -m1 '^LPDDR1 VIOLATIONS:' "$d.run.log")
    if [ -n "$pass" ] && [ "$viol" = "LPDDR1 VIOLATIONS: 0" ]; then
      echo "LPDDR1 $c: $pass; $viol"
    else
      echo "LPDDR1 $c: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run.log)"; fail=1
    fi
  done
fi

if [ -z "${SKIP_NEG:-}" ]; then
  d=$(dname "$NEG_CONFIG")
  build "$NEG_CONFIG"
  for e in $NEG_RULES; do
    n=${e%%:*}; want=${e#*:}; want=${want//\~/ }
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG="$n" > "$d.neg$n.log" 2>&1
    got=$(grep '^LPDDR1 RULE-COUNT' "$d.neg$n.log" | sed 's/^LPDDR1 RULE-COUNT \[[^]]*\] //; s/: [0-9]*$//' | sort -u | paste -sd, -)
    want_s=$(echo "$want" | tr ',' '\n' | sort -u | paste -sd, -)
    if grep -q '^LPDDR1 NEG-UNKNOWN' "$d.neg$n.log"; then
      echo "NEG $n: FAILED: the controller has no such deliberate violation (see $d.neg$n.log)"; fail=1
    elif [ "$got" = "$want_s" ]; then
      echo "NEG $n: reports exactly $got"
    else
      echo "NEG $n: FAILED: reported '$got', expected '$want_s' (see $d.neg$n.log)"; fail=1
    fi
  done
  # the 1.2 V I/O part: drive strength 000 is reserved there (JESD209A-1), the same NEG id on the 1.8 V part uses the reserved code 101
  d=$(dname "$NEG_1V2_CONFIG")
  build "$NEG_1V2_CONFIG"
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG=24 > "$d.neg24.log" 2>&1
  got=$(grep '^LPDDR1 RULE-COUNT' "$d.neg24.log" | sed 's/^LPDDR1 RULE-COUNT \[[^]]*\] //; s/: [0-9]*$//' | sort -u | paste -sd, -)
  if [ "$got" = "MR(reserved)" ]; then echo "NEG 24 (1.2 V I/O): reports exactly $got"; else echo "NEG 24 (1.2 V I/O): FAILED: reported '$got' (see $d.neg24.log)"; fail=1; fi
  d=$(dname "$NEG_CONFIG")
  # gate self-test: a bogus NEG id must be rejected by the controller, report no rule, and so fail an expectation naming a rule
  NEG_BOGUS=${NEG_BOGUS:-99}
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG="$NEG_BOGUS" > "$d.neg$NEG_BOGUS.log" 2>&1
  if grep -q '^LPDDR1 NEG-UNKNOWN' "$d.neg$NEG_BOGUS.log" && ! grep -q '^LPDDR1 RULE-COUNT' "$d.neg$NEG_BOGUS.log"; then
    echo "NEG $NEG_BOGUS (bogus id): rejected as expected"
  else
    echo "NEG $NEG_BOGUS (bogus id): FAILED: the gate accepted an id that does not exist (see $d.neg$NEG_BOGUS.log)"; fail=1
  fi
fi
[ $fail = 0 ] && echo "E2E-LPDDR1: ALL PASS" || echo "E2E-LPDDR1: FAILURES"
exit $fail
