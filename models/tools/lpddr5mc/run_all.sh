#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E gate of the LPDDR5 memory controller core under Carcilator (docs/ref/lpddr5mc). One model per configuration is built (tools/lpddr5mc/build.sh): the controller
# foreign module (crates/lpddr5-mc-carc) drives the DFI PHY module (crates/dfi-phy-carc: PHY + LPDDR5 device model + DFI checker + device checker), the SV bench
# rtl/lpddr5_mc/tb_lpddr5_mc.sv generates the traffic and checks every response with its own scoreboard.
#  1. Clean runs, one per configuration (DFI ratios 1:2 / 1:4 / 2:4 x grades 5500 / 6400 x BG / 16B / 8B, REFab) plus per-bank refresh runs: the bench prints
#     `LPDDR5MC-E2E: PASS`, the checkers `DFI VIOLATIONS: 0` and `DFI DEVICE VIOLATIONS: 0`, the DFI checker's own counts of writes and reads equal the bench's,
#     the controller issued refreshes.
#  2. Seed sweeps: every configuration again for SEEDS seeds (default 20), the same criteria.
#  3. Fault isolation: one run per controller fault knob (+MCFAULT=..., the table below): the device checker must report EXACTLY the rule of the table, the DFI
#     checker nothing, and the run must finish (a timeout is never a catch). A clean control per fault configuration must report nothing: the gate can fail.
# Usage: tools/lpddr5mc/run_all.sh <scratch dir>        (run again with SKIP_BUILD=1 and the SAME scratch dir to reuse the builds)
# Env: SEEDS (default 20), NOPS (default 3000), FNOPS (fault runs, default 4000), RUN_TIMEOUT (s, default 900), CPUS, JOBS (parallel runs, default 6), BUILD_JOBS (default 4),
#      SKIP_FAULTS=1, SKIP_SWEEP=1, CARC_TAG.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$(mkdir -p "$1" && cd "$1" && pwd)
SEEDS=${SEEDS:-20}
NOPS=${NOPS:-3000}
FNOPS=${FNOPS:-4000}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-15,17-31}
JOBS=${JOBS:-6}
BUILD_JOBS=${BUILD_JOBS:-4}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/lpddr5e2e/tmp}
fail=0

# the configurations: <command ratio>:<data ratio>:<tCK ps>:<grade>:<org>  (the nine of crates/lpddr5-mc/tests/common)
CONFIGS="1:4:1250:6400:bg 1:2:1250:6400:b16 2:4:1250:6400:b16 1:4:1455:5500:bg 1:2:1455:5500:b16 1:4:1250:6400:b8 1:2:1250:6400:b8 1:2:2500:6400:b16 1:4:2500:5500:b16"
A=1:4:1250:6400:bg
B=1:2:1250:6400:b16
C=1:4:1250:6400:b8

# id|+MCFAULT|exact device rule|config|extra plusargs
FAULTS="
short:trcd|tRCD|$A|
short:trcdwr|tRCD_WR|$A|
short:trppb|tRPpb|$A|
short:trpab|tRPab|$A|+MAXPOST=0
short:tras|tRAS|$A|
short:trrd|tRRD|$A|
short:tfaw|tFAW|$A|+REFPB=1
short:twr|tWR|$A|
short:trbtp|tRBTP|$A|
short:twtrs|tWTR_S|$A|
short:twtrl|tWTR_L|$A|
short:tppd|tPPD|$A|
short:trtw|tRTW|$A|
short:trfcab|tRFCab|$A|
short:trfcpb|tRFCpb|$A|+REFPB=1
short:tpbr2pbr|tpbR2pbR|$A|+REFPB=1 +PBBATCH=4
short:tpbr2act|tpbR2act|$A|+REFPB=1
short:tmrw|tMRW|$A|
short:tmrd|tMRD|$A|
short:tzqcal|tZQCAL|$A|
short:tzqlat|tZQLAT|$A|
short:trcd|tRCD|$B|
short:trcdwr|tRCD_WR|$B|
short:trppb|tRPpb|$B|
short:trpab|tRPab|$B|+MAXPOST=0
short:tras|tRAS|$B|
short:trrd|tRRD|$B|
short:tfaw|tFAW|$B|+REFPB=1
short:twr|tWR|$B|
short:trbtp|tRBTP|$B|
short:twtr|tWTR|$B|
short:tppd|tPPD|$B|
short:trtw|tRTW|$B|
short:trfcab|tRFCab|$B|
short:trfcpb|tRFCpb|$B|+REFPB=1
short:tpbr2pbr|tpbR2pbR|$B|+REFPB=1 +PBBATCH=4
short:tpbr2act|tpbR2act|$B|+REFPB=1
short:tmrw|tMRW|$B|
short:tmrd|tMRD|$B|
short:tzqcal|tZQCAL|$B|
short:tzqlat|tZQLAT|$B|
nocas|WS_state|$A|
dupcas|WS_dup|$A|
casgap|WS_next|$A|
lateact2|ACT_seq|$A|
mrwgap|MRW_seq|$A|
refskip:3|tREFI_postpone|$A|+IDLE=60000
refburst:2:14|tREFI_postpone|$A|+IDLE=60000
refopen|REF_state|$A|
rdclosed|STATE|$A|
nocas|WS_state|$B|
dupcas|WS_dup|$B|
casgap|WS_next|$B|
lateact2|ACT_seq|$B|
mrwgap|MRW_seq|$B|
refskip:3|tREFI_postpone|$B|+IDLE=60000
refburst:2:14|tREFI_postpone|$B|+IDLE=60000
refopen|REF_state|$B|
rdclosed|STATE|$B|
nocas|WS_state|$C|
dupcas|WS_dup|$C|
casgap|WS_next|$C|
lateact2|ACT_seq|$C|
mrwgap|MRW_seq|$C|
refskip:3|tREFI_postpone|$C|+IDLE=60000
refburst:2:14|tREFI_postpone|$C|+IDLE=60000
refopen|REF_state|$C|
rdclosed|STATE|$C|
"
# the rule hit alone is tCCD plus the data bus overlap it causes (not separable by construction: tCCD = the bus time of one burst)
CASCADE_CFGS="$A $B $C"

# <config> -> <scratch>/<name>; also <name>: r<rc>d<rd>_<tck>_<grade>_<org>
dir_of() { local c=$1 rc rd t g o; IFS=: read -r rc rd t g o <<< "$c"; echo "$S/r${rc}d${rd}_${t}_${g}_${o}"; }

# ---- builds (parallel)
build_one() {
  local c=$1 d rc rd t g o
  d=$(dir_of "$c"); IFS=: read -r rc rd t g o <<< "$c"
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  mkdir -p "$d"
  CPUS=$CPUS timeout 5400 "$HERE/tools/lpddr5mc/build.sh" "$rc" "$rd" "$t" "$g" "$o" "$d" > "$d.build.log" 2>&1 || echo "BUILD FAILED $d (see $d.build.log)"
}
if [ "${SKIP_BUILD:-0}" != 1 ]; then
  # the first build compiles the shared cargo artefacts alone, the others then run in parallel
  first=${CONFIGS%% *}
  build_one "$first"
  export -f build_one dir_of; export HERE CPUS S
  echo "$CONFIGS" | tr ' ' '\n' | grep -v "^$first\$" | xargs -P "$BUILD_JOBS" -I{} bash -c 'build_one {}'
fi
for c in $CONFIGS; do d=$(dir_of "$c"); [ -x "$d/obj/Vtb" ] || { echo "no model for $c ($d)"; fail=1; }; done

# ---- the job list: <label> <dir> <args...>
JL=$S/jobs.txt; : > "$JL"
for c in $CONFIGS; do
  d=$(dir_of "$c")
  echo "$d.clean $d +SEED=1 +NOPS=$NOPS" >> "$JL"
  echo "$d.pbclean $d +SEED=1 +NOPS=$NOPS +REFPB=1" >> "$JL"
  if [ "${SKIP_SWEEP:-0}" != 1 ]; then
    for s in $(seq 1 "$SEEDS"); do
      echo "$d.seed$s $d +SEED=$s +NOPS=$NOPS +WRPCT=$((30 + (s * 7) % 50)) +ROWS=$((2 + s % 5)) +COLS=$((2 + s % 6)) $([ $((s % 4)) = 0 ] && echo +REFPB=1)" >> "$JL"
    done
  fi
done
nf=0
if [ "${SKIP_FAULTS:-0}" != 1 ]; then
  while IFS='|' read -r knob rule cfg extra; do
    [ -z "$knob" ] && continue
    d=$(dir_of "$cfg"); tag=${knob//:/_}
    # the knob's own plusargs first: the first occurrence of a plusarg wins
    echo "$d.f_$tag$(echo "$extra" | tr -d ' +=' ) $d $extra +SEED=$((0x5eed % 1000 + nf)) +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=$knob" >> "$JL"
    nf=$((nf+1))
  done <<< "$FAULTS"
  for cfg in $CASCADE_CFGS; do d=$(dir_of "$cfg"); echo "$d.f_cascade $d +SEED=77 +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=short:tccd" >> "$JL"; done
  for cfg in $A $B $C; do
    d=$(dir_of "$cfg")
    echo "$d.f_ctl $d +SEED=5 +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=none" >> "$JL"
    echo "$d.f_ctl_idle $d +SEED=5 +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=none +IDLE=60000" >> "$JL"
    echo "$d.f_ctl_pb $d +SEED=5 +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=none +REFPB=1 +PBBATCH=4" >> "$JL"
    echo "$d.f_ctl_np $d +SEED=5 +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=none +MAXPOST=0" >> "$JL"
  done
fi
cat > "$S/run_job.sh" <<EOF
#!/bin/bash
label=\$1; d=\$2; shift 2
prlimit --as=\$((16*1024*1024*1024)) -- timeout $RUN_TIMEOUT taskset -c $CPUS "\$d/obj/Vtb" "\$@" > "\$label.log" 2>&1
echo "rc \$?" >> "\$label.log"
EOF
chmod +x "$S/run_job.sh"
if [ "${SKIP_RUN:-0}" != 1 ]; then
  sed 's/ *$//' "$JL" > "$JL.s"
  xargs -a "$JL.s" -P "$JOBS" -L1 "$S/run_job.sh"
fi
echo "ran $(wc -l < "$JL") jobs"

# ---- verdicts
dev_rules() { grep '^DFIPHY DEVICE-RULE-COUNT' "$1" | sed 's/^DFIPHY DEVICE-RULE-COUNT \[[^]]*\] \(.*\): [0-9]*$/\1/' | sort -u | tr '\n' ',' | sed 's/,$//'; }
# prints OK + counts, or the reason
clean_verdict() { # <log> <nops>
  local log=$1 nops=$2 pass dv dd sb cw cr sw sr sub ref
  pass=$(grep -c '^LPDDR5MC-E2E: PASS' "$log")
  dv=$(grep -m1 '^DFI VIOLATIONS:' "$log")
  dd=$(grep -m1 '^DFI DEVICE VIOLATIONS:' "$log")
  sb=$(grep -m1 '^LPDDR5MC SB sent' "$log")
  sw=$(echo "$sb" | sed -n 's/.*writes \([0-9]*\) reads.*/\1/p')
  sr=$(echo "$sb" | sed -n 's/.*reads \([0-9]*\)).*/\1/p')
  cw=$(grep -m1 '^DFIPHY STATS' "$log" | sed -n 's/.* writes \([0-9]*\) reads.*/\1/p')
  cr=$(grep -m1 '^DFIPHY STATS' "$log" | sed -n 's/.* reads \([0-9]*\)$/\1/p')
  sub=$(grep -m1 '^LPDDR5MC STATS' "$log" | sed -n 's/.* submitted \([0-9]*\) naks.*/\1/p')
  ref=$(grep -m1 '^LPDDR5MC STATS' "$log" | awk '{for(i=1;i<=NF;i++){if($i=="refabs"||$i=="refpbs")s+=$(i+1)}print s+0}')
  if [ "$pass" = 1 ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && [ "$dd" = "DFI DEVICE VIOLATIONS: 0" ] && [ "${sub:-0}" = "$nops" ] && [ "${cw:-x}" = "${sw:--}" ] && [ "${cr:-x}" = "${sr:--}" ] && [ "${cw:-0}" -gt 0 ] && [ "${cr:-0}" -gt 0 ] && [ "${ref:-0}" -gt 0 ]; then
    echo "OK writes $cw reads $cr refreshes $ref"
  else
    echo "BAD pass=$pass '$dv' '$dd' submitted=$sub (want $nops) dfi-writes=$cw sb-writes=$sw dfi-reads=$cr sb-reads=$sr refreshes=$ref"
  fi
}

total_clean=0; total_sweep=0; sweep_ok=0
for c in $CONFIGS; do
  d=$(dir_of "$c")
  label="LPDDR5 $c"
  for kind in clean pbclean; do
    v=$(clean_verdict "$d.$kind.log" "$NOPS"); total_clean=$((total_clean+1))
    case "$v" in OK*) echo "$label $kind: PASS; DFI VIOLATIONS: 0; DFI DEVICE VIOLATIONS: 0; ${v#OK }";; *) echo "$label $kind: FAILED: ${v#BAD } (see $d.$kind.log)"; fail=1;; esac
  done
  [ "${SKIP_SWEEP:-0}" = 1 ] && continue
  bad=0; sw=0; swr=0
  for s in $(seq 1 "$SEEDS"); do
    v=$(clean_verdict "$d.seed$s.log" "$NOPS"); total_sweep=$((total_sweep+1))
    case "$v" in OK*) sweep_ok=$((sweep_ok+1)); sw=$((sw + $(echo "$v" | sed 's/.*writes \([0-9]*\) reads.*/\1/'))); swr=$((swr + $(echo "$v" | sed 's/.*reads \([0-9]*\) refreshes.*/\1/')));; *) bad=$((bad+1)); echo "$label seed $s: FAILED: ${v#BAD } (see $d.seed$s.log)"; fail=1;; esac
  done
  echo "$label sweep: $((SEEDS-bad))/$SEEDS seeds clean; $sw writes and $swr reads checked by the bench scoreboard"
done

if [ "${SKIP_FAULTS:-0}" != 1 ]; then
  nf=0; nok=0
  while IFS='|' read -r knob rule cfg extra; do
    [ -z "$knob" ] && continue
    d=$(dir_of "$cfg"); tag=${knob//:/_}; log=$d.f_$tag$(echo "$extra" | tr -d ' +=').log
    nf=$((nf+1))
    got=$(dev_rules "$log")
    dv=$(grep -m1 '^DFI VIOLATIONS:' "$log")
    fin=$(grep -c '^LPDDR5MC-E2E:' "$log"); to=$(grep -c 'TIMEOUT' "$log")
    if [ "$got" = "$rule" ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && [ "$fin" = 1 ] && [ "$to" = 0 ]; then
      nok=$((nok+1)); echo "fault $knob ($cfg $extra): caught by exactly [$got]; $dv"
    else
      echo "fault $knob ($cfg $extra): FAILED: device rules [$got] want [$rule]; '$dv'; finished=$fin timeouts=$to (see $log)"; fail=1
    fi
  done <<< "$FAULTS"
  # tCCD: one clock short overlaps two bursts on the data bus, so the data path rules fire too; pinned as the cascade it is
  for cfg in $CASCADE_CFGS; do
    d=$(dir_of "$cfg"); log=$d.f_cascade.log; got=$(dev_rules "$log"); nf=$((nf+1))
    extra_rules=$(echo "$got" | tr ',' '\n' | grep -v -x -e tCCD -e X_data | tr '\n' ',')
    if echo ",$got," | grep -q ',tCCD,' && [ -z "$extra_rules" ] && [ "$(grep -c '^LPDDR5MC-E2E:' "$log")" = 1 ] && ! grep -q TIMEOUT "$log"; then
      nok=$((nok+1)); echo "fault short:tccd ($cfg): caught by tCCD, with the data bus overlap it causes [$got] (not isolable by construction: tCCD = the bus time of one burst)"
    else echo "fault short:tccd ($cfg): FAILED: [$got]"; fail=1; fi
  done
  # controls: the traffic of every fault run without a fault must be silent
  nc=0; nco=0
  for cfg in $A $B $C; do
    d=$(dir_of "$cfg")
    for k in f_ctl f_ctl_idle f_ctl_pb f_ctl_np; do
      log=$d.$k.log; nc=$((nc+1))
      dd=$(grep -m1 '^DFI DEVICE VIOLATIONS:' "$log"); dv=$(grep -m1 '^DFI VIOLATIONS:' "$log")
      if [ "$dd" = "DFI DEVICE VIOLATIONS: 0" ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && grep -q '^LPDDR5MC-E2E: PASS' "$log"; then nco=$((nco+1)); else echo "control $cfg $k: FAILED: '$dd' '$dv'"; fail=1; fi
    done
  done
  echo "controls (no fault): $nco/$nc silent, as they must be"
  echo "fault isolation: $nok/$nf knobs caught by exactly their own rule"
  [ "$nok" = "$nf" ] || fail=1
fi
echo "E2E-LPDDR5MC: $total_clean clean runs, $sweep_ok/$total_sweep sweep runs clean"
[ $fail = 0 ] && echo "E2E-LPDDR5MC: ALL PASS" || echo "E2E-LPDDR5MC: FAILURES"
exit $fail
