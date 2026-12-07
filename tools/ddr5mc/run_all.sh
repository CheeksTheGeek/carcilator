#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E gate of the DDR5 memory controller core under Carcilator (docs/ref/ddr5mc). One model per configuration is built (tools/ddr5mc/build.sh): the controller
# foreign module (crates/ddr5-mc-carc) drives the DFI PHY module (crates/dfi-phy-carc: PHY + device model + DFI checker + device checker), the SV bench
# rtl/ddr5_mc/tb_ddr5_mc.sv generates the traffic and checks every response with its own scoreboard.
#  1. Clean runs, one per configuration (3 speed grades x 3 widths, REFab and REFsb): the bench prints `DDR5MC-E2E: PASS`, the checkers `DFI VIOLATIONS: 0` and
#     `DFI DEVICE VIOLATIONS: 0`, the DFI checker's own counts of writes and reads equal the bench's, the controller issued refreshes.
#  2. Seed sweeps: every configuration again for SEEDS seeds (default 20), the same criteria.
#  3. Fault isolation: one run per controller fault knob (+MCFAULT=..., the table below): the device checker must report EXACTLY the rule of the table, the DFI
#     checker nothing, and the run must finish (a timeout is never a catch). A clean control with the traffic of the slowest knobs must report nothing: the
#     gate can fail.
# Usage: tools/ddr5mc/run_all.sh <scratch dir>
# Env: SEEDS (default 20), NOPS (default 3000), RUN_TIMEOUT (s, default 300), CPUS, SKIP_FAULTS=1, SKIP_SWEEP=1, CONFIGS (clean configurations, "<width>:<grade><bin>:<refresh 0|1>").
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
SEEDS=${SEEDS:-20}
NOPS=${NOPS:-3000}
RUN_TIMEOUT=${RUN_TIMEOUT:-300}
CPUS=${CPUS:-1-15,17-31}
CONFIGS=${CONFIGS:-"8:4800B:0 8:4800B:1 16:5600B:0 4:3200A:0 8:6400C:0 16:4800B:0"}
fail=0

# id|+MCFAULT|exact device rule|config (width:gradebin:refresh)|extra plusargs
FAULTS="
short:trcd|tRCD|8:4800B:0|
short:trp|tRP|8:4800B:0|
short:tras|tRAS|8:4800B:0|
short:trrds|tRRD_S|8:4800B:0|
short:trrdl|tRRD_L|8:4800B:0|
short:tccdl|tCCD_L|8:4800B:0|
short:tccdlwr|tCCD_L_WR2|8:4800B:0|
short:twtrs|tWTR_S|8:4800B:0|
short:twtrl|tWTR_L|8:4800B:0|+ONLYBG=0
short:trtw|tRTW|8:4800B:0|
short:trtp|tRTP|8:4800B:0|
short:twr|tWR|8:4800B:0|
short:trfc|tRFC1|8:4800B:0|
short:trfcsb|tRFCsb|8:4800B:1|
short:trefsbrd|tREFSBRD|8:4800B:1|
short:tfaw|tFAW|16:4800B:0|
bg:tccdl|tCCD_L|8:4800B:0|
bg:trrdl|tRRD_L|8:4800B:0|
bg:twtrl|tWTR_L|8:4800B:0|
bg:tccdlwr|tCCD_L_WR2|8:4800B:0|
refskip:3|tREFI(postpone)|8:4800B:0|+NOPS=160 +GAP=300
refburst:2:5|tREFI(burst)|8:4800B:0|+NOPS=12000
"

declare -A BUILT
# build <width> <grade+bin> <refresh> -> prints the run directory
build() {
  local w=$1 gb=$2 r=$3 g=${2%?} b=${2: -1} d
  d=$S/x${w}_${gb}_r$r
  if [ -z "${BUILT[$d]:-}" ]; then
    if [ ! -x "$d/obj/Vtb" ]; then
      CPUS=$CPUS timeout 3000 "$HERE/tools/ddr5mc/build.sh" "$w" 16 "$g" "$b" "$r" "$d" > "$d.build.log" 2>&1 || { echo "BUILD FAILED $d (see $d.build.log)" >&2; fail=1; return 1; }
    fi
    BUILT[$d]=1
  fi
  echo "$d"
}

run() { # <dir> <log> args...
  local d=$1 log=$2; shift 2
  prlimit --as=$((16*1024*1024*1024)) -- timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$d/obj/Vtb" "$@" > "$log" 2>&1
}

# verdict of a clean run: prints OK + counts, or the reason
clean_verdict() { # <log> <nops> <refresh>
  local log=$1 nops=$2 r=$3 pass dv dd sb cw cr sw sr sub ref
  pass=$(grep -c '^DDR5MC-E2E: PASS' "$log")
  dv=$(grep -m1 '^DFI VIOLATIONS:' "$log")
  dd=$(grep -m1 '^DFI DEVICE VIOLATIONS:' "$log")
  sb=$(grep -m1 '^DDR5MC SB sent' "$log")
  sw=$(echo "$sb" | sed -n 's/.*writes \([0-9]*\) reads.*/\1/p')
  sr=$(echo "$sb" | sed -n 's/.*reads \([0-9]*\)).*/\1/p')
  cw=$(grep -m1 '^DFIPHY STATS' "$log" | sed -n 's/.* writes \([0-9]*\) reads.*/\1/p')
  cr=$(grep -m1 '^DFIPHY STATS' "$log" | sed -n 's/.* reads \([0-9]*\)$/\1/p')
  sub=$(grep -m1 '^DDR5MC STATS' "$log" | sed -n 's/.* submitted \([0-9]*\) naks.*/\1/p')
  if [ "$r" = 1 ]; then ref=$(grep -m1 '^DDR5MC STATS' "$log" | sed -n 's/.* refsbs \([0-9]*\) .*/\1/p'); else ref=$(grep -m1 '^DDR5MC STATS' "$log" | sed -n 's/.* refabs \([0-9]*\) .*/\1/p'); fi
  if [ "$pass" = 1 ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && [ "$dd" = "DFI DEVICE VIOLATIONS: 0" ] && [ "${sub:-0}" = "$nops" ] && [ "${cw:-x}" = "${sw:--}" ] && [ "${cr:-x}" = "${sr:--}" ] && [ "${cw:-0}" -gt 0 ] && [ "${cr:-0}" -gt 0 ] && [ "${ref:-0}" -gt 0 ]; then
    echo "OK writes $cw reads $cr refreshes $ref"
  else
    echo "BAD pass=$pass '$dv' '$dd' submitted=$sub (want $nops) dfi-writes=$cw sb-writes=$sw dfi-reads=$cr sb-reads=$sr refreshes=$ref"
  fi
}

total_clean=0; total_sweep=0; sweep_ok=0
for c in $CONFIGS; do
  w=${c%%:*}; rest=${c#*:}; gb=${rest%%:*}; r=${rest#*:}
  d=$(build "$w" "$gb" "$r") || { fail=1; continue; }
  label="x$w DDR5-${gb} $([ "$r" = 1 ] && echo REFsb || echo REFab)"
  run "$d" "$d.clean.log" +SEED=1 +NOPS="$NOPS"
  v=$(clean_verdict "$d.clean.log" "$NOPS" "$r"); total_clean=$((total_clean+1))
  case "$v" in OK*) echo "$label clean: PASS; DFI VIOLATIONS: 0; DFI DEVICE VIOLATIONS: 0; ${v#OK }";; *) echo "$label clean: FAILED: ${v#BAD } (see $d.clean.log)"; fail=1;; esac
  [ "${SKIP_SWEEP:-0}" = 1 ] && continue
  bad=0; sw=0; swr=0
  for s in $(seq 1 "$SEEDS"); do
    run "$d" "$d.seed$s.log" +SEED="$s" +NOPS="$NOPS" +WRPCT=$((30 + (s * 7) % 50)) +ROWS=$((2 + s % 5)) +COLS=$((2 + s % 6))
    v=$(clean_verdict "$d.seed$s.log" "$NOPS" "$r"); total_sweep=$((total_sweep+1))
    case "$v" in OK*) sweep_ok=$((sweep_ok+1)); sw=$((sw + $(echo "$v" | sed 's/.*writes \([0-9]*\) reads.*/\1/'))); swr=$((swr + $(echo "$v" | sed 's/.*reads \([0-9]*\) refreshes.*/\1/')));; *) bad=$((bad+1)); echo "$label seed $s: FAILED: ${v#BAD } (see $d.seed$s.log)"; fail=1;; esac
  done
  echo "$label sweep: $((SEEDS-bad))/$SEEDS seeds clean; $sw writes and $swr reads checked by the bench scoreboard"
done

if [ "${SKIP_FAULTS:-0}" != 1 ]; then
  nf=0; nok=0
  while IFS='|' read -r knob rule cfg extra; do
    [ -z "$knob" ] && continue
    w=${cfg%%:*}; rest=${cfg#*:}; gb=${rest%%:*}; r=${rest#*:}
    d=$(build "$w" "$gb" "$r") || { fail=1; continue; }
    tag=${knob//:/_}; log=$d.f_$tag.log
    # shellcheck disable=SC2086
    # the knob's own plusargs first: the first occurrence of a plusarg wins
    run "$d" "$log" $extra +SEED=$((0x5eed % 1000 + nf)) +NOPS=3000 +PHYUPD=0 +MCFAULT="$knob"
    nf=$((nf+1))
    got=$(grep '^DFIPHY DEVICE-RULE-COUNT' "$log" | sed 's/^DFIPHY DEVICE-RULE-COUNT \[[^]]*\] \(.*\): [0-9]*$/\1/' | sort -u | tr '\n' ',' | sed 's/,$//')
    dv=$(grep -m1 '^DFI VIOLATIONS:' "$log")
    fin=$(grep -c '^DDR5MC-E2E:' "$log"); to=$(grep -c 'TIMEOUT' "$log")
    if [ "$got" = "$rule" ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && [ "$fin" = 1 ] && [ "$to" = 0 ]; then
      nok=$((nok+1)); echo "fault $knob ($cfg): caught by exactly [$got]; $dv"
    else
      echo "fault $knob ($cfg): FAILED: device rules [$got] want [$rule]; '$dv'; finished=$fin timeouts=$to (see $log)"; fail=1
    fi
  done <<< "$FAULTS"
  # tCCD_S: one clock short overlaps two bursts on the data bus, so the data path rules fire too; pinned as the cascade it is
  d=$(build 8 4800B 0) || fail=1
  {
    run "$d" "$d.f_cascade.log" +SEED=77 +NOPS=3000 +PHYUPD=0 +MCFAULT=short:tccds
    got=$(grep '^DFIPHY DEVICE-RULE-COUNT' "$d.f_cascade.log" | sed 's/^DFIPHY DEVICE-RULE-COUNT \[[^]]*\] \(.*\): [0-9]*$/\1/' | sort -u | tr '\n' ',' | sed 's/,$//')
    if echo ",$got," | grep -q ',tCCD_S,' && [ "$(echo "$got" | tr ',' '\n' | wc -l)" -gt 1 ] && ! grep -q '^DFI VIOLATIONS: 0' "$d.f_cascade.log"; then
      echo "fault short:tccds: caught by tCCD_S, with the data overlap cascade [$got] (not isolable by construction: tCCD_S = BL16/2)"
    else echo "fault short:tccds: FAILED: [$got]"; fail=1; fi
  }
  # control: the traffic of the slowest knobs without a fault must be silent
  for ex in "+NOPS=160 +GAP=300" "+NOPS=12000"; do
    d=$(build 8 4800B 0) || { fail=1; continue; }
    # shellcheck disable=SC2086
    run "$d" "$d.f_ctl.log" +SEED=5 +PHYUPD=0 +MCFAULT=none $ex
    dd=$(grep -m1 '^DFI DEVICE VIOLATIONS:' "$d.f_ctl.log"); dv=$(grep -m1 '^DFI VIOLATIONS:' "$d.f_ctl.log")
    if [ "$dd" = "DFI DEVICE VIOLATIONS: 0" ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && grep -q '^DDR5MC-E2E: PASS' "$d.f_ctl.log"; then echo "control (no fault, $ex): silent, as it must be"; else echo "control (no fault, $ex): FAILED: '$dd' '$dv'"; fail=1; fi
  done
  echo "fault isolation: $nok/$nf knobs caught by exactly their own rule"
  [ "$nok" = "$nf" ] || fail=1
fi
echo "E2E-DDR5MC: $total_clean clean runs, $sweep_ok/$total_sweep sweep runs clean"
[ $fail = 0 ] && echo "E2E-DDR5MC: ALL PASS" || echo "E2E-DDR5MC: FAILURES"
exit $fail
