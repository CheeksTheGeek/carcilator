#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-DFI gate under Carcilator. For every (memory, config) of the matrix one model is built (tools/dfi/build.sh): an SV DFI 6.0.1 controller
# (rtl/dfi_ref/tb_dfi_<mem>.sv) drives the PHY foreign module (crates/dfi-phy-carc), which drives the device model at the pins, with the DFI checker on
# the interface and the device checker at the pins. The clean run must print `DFI-<MEM>: PASS`, `DFI VIOLATIONS: 0`, `DFI DEVICE VIOLATIONS: 0`, the
# checker must have seen the whole traffic (STATS commands > 0, writes and reads equal to the transactions) and the mode register written over the DFI
# must have arrived. Then the negative runs: one deliberate one-step DFI fault per run (+NEG=<id>, the tables below): the run must print `DFI NEG-FIRED <id>`
# and the DFI checker must report EXACTLY the rule set of the table (the second rule of a pair is the same fault seen by the pairing rule, the reason is in the
# table); a run that timed out, did not fire, or reports another set fails. A rule set `-` is a fault that is no DFI rule (the DFI 5.x WCK toggle encoding at 2:1
# on a 6.0.1 PHY): the DFI checker must stay silent and the device must report violations. A bogus id (+NEG=99) must not fire: the gate can fail.
# Usage: tools/dfi/run_all.sh <scratch dir> [mems...]   (mems: ddr5 lpddr5 lpddr6; default ddr5 lpddr5 lpddr6)
# Env: DDR5_CONFIGS (default "8:4800B 16:5600B 4:3200A 8:6400C", <width>:<grade><bin>; the first one also gets the negative runs),
#      LPDDR5_CONFIGS (default "1:2 1:4 2:4", <command ratio>:<data ratio>; all get the negative runs), LPDDR6_CONFIGS (default "1:2 2:4"), RUN_TIMEOUT (s, default 600),
#      CPUS, NTXN (default 12), SKIP_NEG=1.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
MEMS=${*:-"ddr5 lpddr5 lpddr6"}
NTXN=${NTXN:-12}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
CPUS=${CPUS:-1-15,17-31}
fail=0

# id|rules reported (exact, comma separated)|why the second rule is there
NEG_DDR5="
1|DFI6-WR-1,DFI6-WR-2|none at the expected tick, and the late enable is one with no command pending
2|DFI6-RD-3,DFI6-RD-5|a short read enable leaves one dfi_rddata_valid with no enable behind it
3|DFI6-WR-4|
4|DFI6-CA-1|
5|DFI6-UPD-3|
6|DFI6-LPC-8|
7|DFI6-RD-1,DFI6-RD-2|a late read enable is also an enable with no command pending
8|DFI6-WR-3|
9|DFI6-INIT-1|
10|DFI6-RD-6|
11|DFI6-LPD-8|
12|DFI6-UPD-2|
13|DFI6-INIT-2|
14|DFI6-UPD-4|
15|DFI6-UPD-6|
17|DFI6-INIT-8|
"
NEG_LPDDR5="
1|DFI6-WR-1,DFI6-WR-2|none at the expected tick, and the late enable is one with no command pending
2|DFI6-RD-3,DFI6-RD-5|a short read enable leaves one dfi_rddata_valid with no enable behind it
3|DFI6-WR-4|
5|DFI6-UPD-3|
6|DFI6-LPC-8|
7|DFI6-RD-1,DFI6-RD-2|a late read enable is also an enable with no command pending
8|DFI6-WR-3|
9|DFI6-INIT-1|
10|DFI6-RD-6|
11|DFI6-LPD-8|
12|DFI6-UPD-2|
13|DFI6-INIT-2|
14|DFI6-UPD-4|
15|DFI6-UPD-6|
17|DFI6-INIT-8|
19|DFI6-WCK-3|
20|DFI6-WCK-2|
21|-|the DFI 5.x toggle encoding at 2:1 WCK:CK is no DFI rule, the device sees a half-rate WCK
"
NEG_LPDDR6="
1|DFI6-WR-1,DFI6-WR-2|none at the expected tick, and the late enable is one with no command pending
2|DFI6-RD-3,DFI6-RD-5|a short read enable leaves one dfi_rddata_valid with no enable behind it
3|DFI6-WR-4|
4|DFI6-CA-1|
5|DFI6-UPD-3|
6|DFI6-LPC-8|
7|DFI6-RD-1,DFI6-RD-2|a late read enable is also an enable with no command pending
8|DFI6-WR-3|
9|DFI6-INIT-1|
10|DFI6-RD-6|
11|DFI6-LPD-8|
12|DFI6-UPD-2|
13|DFI6-INIT-2|
14|DFI6-UPD-4|
15|DFI6-UPD-6|
17|DFI6-INIT-8|
19|DFI6-WCK-3|
20|DFI6-WCK-2|
"

DDR5_CONFIGS=${DDR5_CONFIGS:-"8:4800B 16:5600B 4:3200A 8:6400C"}
LPDDR5_CONFIGS=${LPDDR5_CONFIGS:-"1:2 1:4 2:4"}
LPDDR6_CONFIGS=${LPDDR6_CONFIGS:-"1:2 2:4"}
# build arguments of dfi_params and the mode register the testbench writes over the DFI
cfg_args() {
  local c=${1#*:} g
  case "$1" in
    ddr5:*) g=${c#*:}; echo "${c%%:*} 16 ${g%?} ${g: -1}" ;;
    lpddr5:*|lpddr6:*) echo "${c%%:*} ${c##*:}" ;;
  esac
}
mra_of() { case "$1" in ddr5) echo 10;; lpddr5) echo 14;; lpddr6) echo 13;; esac; }

run_mem() {
  local label=$1 negs=$2 mem=${1%%:*} d args neg_tab
  d=$S/${label//:/_}
  mkdir -p "$d"
  args=$(cfg_args "$label")
  if [ ! -x "$d/obj/Vtb" ]; then
    # shellcheck disable=SC2086
    CPUS=$CPUS timeout 3000 "$HERE/tools/dfi/build.sh" "$mem" $args "$d" > "$d.build.log" 2>&1 || { echo "$label: BUILD FAILED (see $d.build.log)"; fail=1; return; }
  fi
  local up=${mem^^} mra
  mra=$(mra_of "$mem")
  timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" +NTXN="$NTXN" > "$d.run.log" 2>&1
  local pass dv dd st cmd wr rd mr
  pass=$(grep -m1 "^DFI-$up: PASS" "$d.run.log")
  dv=$(grep -m1 '^DFI VIOLATIONS:' "$d.run.log")
  dd=$(grep -m1 '^DFI DEVICE VIOLATIONS:' "$d.run.log")
  st=$(grep -m1 '^DFIPHY STATS' "$d.run.log")
  cmd=$(echo "$st" | sed -n 's/.* commands \([0-9]*\) writes.*/\1/p')
  wr=$(echo "$st" | sed -n 's/.* writes \([0-9]*\) reads.*/\1/p')
  rd=$(echo "$st" | sed -n 's/.* reads \([0-9]*\)$/\1/p')
  mr=$(grep -m1 '^DFIPHY MR' "$d.run.log" | sed 's/.*\] //')
  if [ -n "$pass" ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && [ "$dd" = "DFI DEVICE VIOLATIONS: 0" ] && [ "${cmd:-0}" -gt 0 ] && [ "${wr:-0}" = "$NTXN" ] && [ "${rd:-0}" = "$NTXN" ] && [ "$mr" = "$mra = 0x31" ]; then
    echo "$label: $pass; $dv; $dd; the checker saw $cmd commands, $wr writes, $rd reads; mode register over the DFI: MR$mr"
  else
    echo "$label: FAILED: ${pass:-no PASS line}; ${dv:-no DFI VIOLATIONS line}; ${dd:-no device line}; commands '$cmd' writes '$wr' reads '$rd' MR '$mr' (see $d.run.log)"; fail=1
  fi
  if [ "${SKIP_NEG:-0}" = 1 ] || [ "$negs" != 1 ]; then return; fi
  local tv=NEG_$up
  neg_tab=${!tv}
  while IFS='|' read -r id rules why; do
    [ -z "$id" ] && continue
    # the 5.x toggle encoding is a 2:1 WCK:CK matter: only the configurations with a data ratio of twice the command ratio
    if [ "$id" = 21 ]; then
      local cc=${label#*:}
      [ $(( ${cc##*:} / ${cc%%:*} )) = 2 ] || continue
    fi
    timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" +NTXN="$NTXN" +NEG="$id" +DFIPHY_QUIET > "$d.neg$id.log" 2>&1
    local fired got to devv ok=0
    fired=$(grep -c "^DFI NEG-FIRED $id\$" "$d.neg$id.log")
    to=$(grep -c 'TIMEOUT' "$d.neg$id.log")
    got=$(grep '^DFIPHY RULE-COUNT' "$d.neg$id.log" | sed 's/^DFIPHY RULE-COUNT \[[^]]*\] \(.*\): [0-9]*$/\1/' | sort -u | tr '\n' ',' | sed 's/,$//')
    devv=$(grep -m1 '^DFI DEVICE VIOLATIONS:' "$d.neg$id.log" | sed 's/.*: //')
    if [ "$rules" = "-" ]; then
      if [ -z "$got" ] && [ "${devv:-0}" -gt 0 ]; then ok=1; fi
    else
      if [ "$got" = "$rules" ]; then ok=1; fi
    fi
    if [ "$fired" = 1 ] && [ "$to" = 0 ] && [ $ok = 1 ]; then
      echo "$label NEG $id: caught by exactly [${got:--}], device violations ${devv:-0}${why:+ ($why)}"
    else
      echo "$label NEG $id: FAILED: fired=$fired timeouts=$to rules=[$got] expected [$rules] device=$devv (see $d.neg$id.log)"; fail=1
    fi
  done <<< "$neg_tab"
  timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" +NTXN="$NTXN" +NEG=99 +DFIPHY_QUIET > "$d.neg99.log" 2>&1
  if grep -q '^DFI NEG-FIRED' "$d.neg99.log"; then echo "$label bogus NEG 99 FIRED: the gate cannot fail"; fail=1; else echo "$label bogus NEG 99: no NEG-FIRED line, the gate rejects it (as intended)"; fi
}

for m in $MEMS; do
  case "$m" in
    ddr5) first=1; for c in $DDR5_CONFIGS; do run_mem "ddr5:$c" $first; first=0; done ;;
    lpddr5) for c in $LPDDR5_CONFIGS; do run_mem "lpddr5:$c" 1; done ;;
    lpddr6) for c in $LPDDR6_CONFIGS; do run_mem "lpddr6:$c" 1; done ;;
    *) echo "unknown memory $m"; fail=1 ;;
  esac
done
[ $fail = 0 ] && echo "E2E-DFI: ALL PASS" || echo "E2E-DFI: FAILURES"
exit $fail
