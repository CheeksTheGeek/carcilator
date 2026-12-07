#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-LPDDR2 gate under Carcilator. For every configuration of the matrix one model is built (tools/lpddr2/build.sh) and run with the reference
# controller: power-up with Device Auto-Initialization, ZQ initialization, mode register checks (MR0 / MR4 / MR8 / MR20 / MR21, DQ calibration
# patterns), random traffic (BL4 / BL8 / BL16, DM, BST, auto precharge) with REFab / REFpb, power-down, self refresh with PASR, MR4 temperature
# and de-rated timings, ZQ calibration, deep power-down and re-initialization (SDRAM); the overlay window with unlock / erase / program /
# suspend / resume and array read back (NVM). Every run must print `LPDDR2: PASS (...)` and `LPDDR2 VIOLATIONS: 0`. Then the strobe-window runs
# (+TDQSS=75 / 125: the data exactly at the ends of tDQSS must stay clean) and the negative runs: one deliberate one-step violation per
# controller rule (+NEG=<n> of one already built model) must report exactly its rule(s) (the `LPDDR2 RULE-COUNT` lines), no other.
# Usage: tools/lpddr2/run_all.sh <scratch dir>
# Env: CONFIGS ("kind:width:density:bin[:rdb:rb8:nvm_trcd_ps] ..."), NTXN (default 1500; LONG=1: LONG_NTXN, default 40000, with more seeds),
#      NEG_SDRAM / NEG_NVM (configs of the negative runs), SKIP_NEG=1, NEG_ONLY=1, RUN_TIMEOUT (s, default 3000).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
CONFIGS=${CONFIGS:-"S4:16:4Gb:800 S4:32:2Gb:1066 S4:16:1Gb:333 S4:32:512Mb:533 S4:16:6Gb:667 S4:8:1Gb:400 S2:16:1Gb:800 S2:32:512Mb:400 S2:8:256Mb:933 NVM:16:1Gb:800 NVM:32:1Gb:400:64:0:60000 NVM:16:1Gb:200:32:1:100000 NVM:8:512Mb:466 NVM:32:2Gb:1066:128:0:15000"}
NTXN=${NTXN:-1500}
SEEDS="1"
if [ -n "${LONG:-}" ]; then NTXN=${LONG_NTXN:-40000}; SEEDS="1 2 3"; fi
NEG_SDRAM=${NEG_SDRAM:-S4:16:4Gb:800}
NEG_NVM=${NEG_NVM:-NVM:16:1Gb:800}
RUN_TIMEOUT=${RUN_TIMEOUT:-3000}
# id:expected rules (comma separated, as printed by the device)
NEG_RULES_SDRAM=${NEG_RULES_SDRAM:-"1:tRCD 2:tRPpb 3:tRAS 4:tRRD 5:tCCD,burst_interrupt 6:tWTR 7:tRFCab 8:tFAW 9:tWR 10:tRTP 11:tMRW,mr_state 12:tMRR 13:tZQCL 14:tZQCS 15:tZQRESET 16:tXP 17:tXSR 18:tCKESR 19:tRPab 20:mr_value 21:bank_state 22:tRTW 23:tRFCpb 24:burst_interrupt 25:tDPD 26:tDQSS 27:tDQSS 28:pd_entry 29:sr_entry 30:tCKE 31:MRR_seq 32:ap_busy"}
NEG_RULES_NVM=${NEG_RULES_NVM:-"101:tRP(NVM) 102:tRCD(NVM) 103:tRRD(NVM) 104:tRC(NVM) 105:tRAS(NVM) 106:tWRA 107:RD_ACT 108:nvm_state 109:MRW_seq 110:ow_state 111:ow_command 112:ow_busy"}
fail=0

dir_of() { echo "$S/$(echo "$1" | tr ':' '_')"; }

build() {
  local c=$1 d
  d=$(dir_of "$c")
  [ -x "$d/obj/Vtb" ] && return 0
  IFS=: read -r kind width dens bin rdb rb8 trcd <<< "$c"
  local nvm=()
  [ -n "${rdb:-}" ] && nvm=(-n "$rdb" "$rb8" "$trcd")
  mkdir -p "$d"
  timeout 3000 "$HERE/tools/lpddr2/build.sh" "$kind" "$width" "$dens" "$bin" "$d" "${nvm[@]}" -G NTXN="$NTXN" > "$d.build.log" 2>&1
}

run_cfg() {
  local c=$1 d label pass viol seed args
  d=$(dir_of "$c")
  build "$c"
  for seed in $SEEDS; do
    args=""; [ "$seed" != 1 ] && args="+SEED=$seed"
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" $args > "$d.run$seed.log" 2>&1
    pass=$(grep -m1 '^LPDDR2: PASS' "$d.run$seed.log")
    viol=$(grep -m1 '^LPDDR2 VIOLATIONS:' "$d.run$seed.log")
    label="LPDDR2 $c seed $seed"
    if [ -n "$pass" ] && [ "$viol" = "LPDDR2 VIOLATIONS: 0" ]; then
      echo "$label: $pass; $viol"
    else
      echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.run$seed.log)"; fail=1
    fi
  done
}

neg_cfg() {
  local c=$1 rules=$2 d e n want got want_s
  d=$(dir_of "$c")
  build "$c"
  for e in $rules; do
    n=${e%%:*}; want=${e#*:}
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG="$n" > "$d.neg$n.log" 2>&1
    got=$(grep '^LPDDR2 RULE-COUNT' "$d.neg$n.log" | sed 's/^LPDDR2 RULE-COUNT \[[^]]*\] //; s/: [0-9]*$//' | sort -u | paste -sd, -)
    want_s=$(echo "$want" | tr ',' '\n' | sort -u | paste -sd, -)
    if grep -q '^LPDDR2 NEG-UNKNOWN' "$d.neg$n.log"; then
      echo "NEG $n ($c): FAILED: the controller has no such deliberate violation (see $d.neg$n.log)"; fail=1
    elif [ "$got" = "$want_s" ]; then
      echo "NEG $n ($c): reports exactly $got"
    else
      echo "NEG $n ($c): FAILED: reported '$got', expected '$want_s' (see $d.neg$n.log)"; fail=1
    fi
  done
}

if [ -z "${NEG_ONLY:-}" ]; then
  for c in $CONFIGS; do run_cfg "$c"; done
  # the data strobe at both ends of the tDQSS window (JESD209-2F Table 103: 0.75 .. 1.25 tCK) must be clean
  d=$(dir_of "${CONFIGS%% *}")
  for pct in 75 125; do
    timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +TDQSS=$pct > "$d.tdqss$pct.log" 2>&1
    pass=$(grep -m1 '^LPDDR2: PASS' "$d.tdqss$pct.log"); viol=$(grep -m1 '^LPDDR2 VIOLATIONS:' "$d.tdqss$pct.log")
    if [ -n "$pass" ] && [ "$viol" = "LPDDR2 VIOLATIONS: 0" ]; then echo "TDQSS=$pct%: $pass; $viol"; else echo "TDQSS=$pct%: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line} (see $d.tdqss$pct.log)"; fail=1; fi
  done
fi

if [ -z "${SKIP_NEG:-}" ]; then
  neg_cfg "$NEG_SDRAM" "$NEG_RULES_SDRAM"
  neg_cfg "$NEG_NVM" "$NEG_RULES_NVM"
  # gate self-test: a bogus NEG id must be rejected by the controller, report no rule, and so fail an expectation naming a rule
  NEG_BOGUS=${NEG_BOGUS:-99}
  d=$(dir_of "$NEG_SDRAM")
  timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG="$NEG_BOGUS" > "$d.neg$NEG_BOGUS.log" 2>&1
  if grep -q '^LPDDR2 NEG-UNKNOWN' "$d.neg$NEG_BOGUS.log" && ! grep -q '^LPDDR2 RULE-COUNT' "$d.neg$NEG_BOGUS.log"; then
    echo "NEG $NEG_BOGUS (bogus id): rejected as expected"
  else
    echo "NEG $NEG_BOGUS (bogus id): FAILED: the gate accepted an id that does not exist (see $d.neg$NEG_BOGUS.log)"; fail=1
  fi
fi
[ $fail = 0 ] && echo "E2E-LPDDR2: ALL PASS" || echo "E2E-LPDDR2: FAILURES"
exit $fail
