#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E gate of the LPDDR4 memory controller core under Carcilator (docs/ref/lpddr4mc). One model per configuration is built (tools/lpddr4mc/build.sh): the controller
# foreign module (crates/lpddr4-mc-carc) drives the DFI PHY module (crates/dfi-phy-carc: DFI 4.0 / 5.2 LPDDR4 PHY + device model + DFI checker + device checker), the SV bench
# rtl/lpddr4_mc/tb_lpddr4_mc.sv generates the traffic and checks every response with its own scoreboard.
#  1. Clean runs, one per configuration (the 7 speed classes of crates/lpddr4-mc/tests at DFI ratio 1:2, and two at 1:1; REFab, plus a per-bank refresh run): the bench prints
#     `LPDDR4MC-E2E: PASS`, the checkers `DFI VIOLATIONS: 0` and `DFI DEVICE VIOLATIONS: 0`, the DFI checker's own counts of writes and reads equal the bench's,
#     the controller issued refreshes.
#  2. Seed sweeps: every configuration again for SEEDS seeds (default 20) with varying traffic shape, REFpb every 4th seed, auto-precharge every 3rd, the same criteria.
#  3. Fault isolation: one run per controller fault knob (+MCFAULT=..., the table below): the device checker must report EXACTLY the rule of the table, the DFI
#     checker nothing, and the run must finish (a timeout is never a catch). A clean control per fault configuration must report nothing: the gate can fail.
# Usage: tools/lpddr4mc/run_all.sh <scratch dir>        (run again with SKIP_BUILD=1 and the SAME scratch dir to reuse the builds)
# Env: SEEDS (default 20), FSEEDS (seeds per Short fault, default 3; tRAS uses SEEDS), NOPS (default 3000), FNOPS (fault runs, default 4000), RUN_TIMEOUT (s, default 900), CPUS, JOBS (parallel runs, default 6), BUILD_JOBS (default 4),
#      SKIP_FAULTS=1, SKIP_SWEEP=1, SKIP_RUN=1.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$(mkdir -p "$1" && cd "$1" && pwd)
SEEDS=${SEEDS:-20}
FSEEDS=${FSEEDS:-3}
NOPS=${NOPS:-3000}
FNOPS=${FNOPS:-4000}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-15,17-31}
JOBS=${JOBS:-6}
BUILD_JOBS=${BUILD_JOBS:-4}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/lp4e2e/tmp}
fail=0

# the configurations: <DFI ratio>:<tCK ps>:<rate Mbps>:<density Gb>  (the seven of crates/lpddr4-mc/tests/common at 1:2, and two at 1:1)
CONFIGS="2:468:4267:8 2:625:3200:8 2:625:3200:16 2:938:2133:4 2:1250:1600:2 2:1875:1066:8 2:3750:533:1 1:625:3200:8 1:3750:533:1"
A=2:625:3200:8
B=2:468:4267:8
C=2:3750:533:1

# id|+MCFAULT|exact device rules (comma separated, sorted)|config|extra plusargs
# tRC and tFAW are implied by other limits (not separable: a controller one clock short on them reports nothing), tRRD of 4 nCK or less is the four cycles of one ACT (config C)
LIMS="trcd:tRCD: trppb:tRPpb: trpab:tRPab:+MAXPOST=0 tras:tRAS: trrd:tRRD: tppd:tPPD: trtp:tRTP: twr:tWR: twtr:tWTR: trtw:tRTW: trfcab:tRFCab: trfcpb:tRFCpb:+REFPB=1 tpbr2pbr:tpbR2pbR:+REFPB=1_+PBBATCH=4 appre:AP(precharge):+AUTOPRE=1 tmrd:tMRD: tmrw:tMRW: tzqcal:tZQCAL: tzqlat:tZQLAT:"
FAULTS=""
for cfg in $A $B $C; do
  for l in $LIMS; do
    IFS=: read -r knob rule extra <<< "$l"
    [ "$cfg" = $C ] && [ "$knob" = trrd ] && continue
    r=$rule; [ "$cfg" = $C ] && [ "$knob" = tmrd ] && r="tMRD,tMRW"
    FAULTS="$FAULTS
short:$knob|$r|$cfg|$(echo "$extra" | tr '_' ' ')"
  done
done
PFAULTS="
actgap|CMD(sequence)|$A|
mrwgap|CMD(sequence)|$A|
refopen|STATE|$A|
rdclosed|STATE|$A|
actopen|STATE|$A|
pbrepeat|REFpb(order)|$A|+REFPB=1
mrreserved|MR(reserved)|$A|
mrband|MR(frequency)|$A|
rfu|CMD(RFU)|$A|
initearly|tINIT3|$A|
refskip:3|tREFI(postpone)|$A|+IDLE=60000
refburst:1:17|tREFI(burst)|$A|
refopen|STATE|$B|
rdclosed|STATE|$B|
actgap|CMD(sequence)|$B|
refskip:3|tREFI(postpone)|$B|+IDLE=60000
refopen|STATE|$C|
rdclosed|STATE|$C|
actgap|CMD(sequence)|$C|
refskip:3|tREFI(postpone)|$C|+IDLE=60000
"
FAULTS="$FAULTS
$PFAULTS"
# tCCD: one clock short overlaps two data bursts, so the strobe / data rules fire too; tCCD must be hit and nothing but the data bus overlap rules may be
CASCADE_CFGS="$A $B $C"
CASCADE_OK="tCCD WR(strobe) tDQSS tWPRE tWPST tDQS2DQ tDQSQ RD(strobe) tRPRE tRPST tDQSCK X_data"

dir_of() { local c=$1 r t g d; IFS=: read -r r t g d <<< "$c"; echo "$S/r${r}_${t}_${g}_${d}"; }

# ---- builds (parallel)
build_one() {
  local c=$1 d r t g n
  d=$(dir_of "$c"); IFS=: read -r r t g n <<< "$c"
  if [ -x "$d/obj/Vtb" ]; then return 0; fi
  mkdir -p "$d"
  CPUS=$CPUS timeout 5400 "$HERE/tools/lpddr4mc/build.sh" "$r" "$t" "$g" "$n" "$d" > "$d.build.log" 2>&1 || echo "BUILD FAILED $d (see $d.build.log)"
}
if [ "${SKIP_BUILD:-0}" != 1 ]; then
  # the first build compiles the shared cargo artefacts alone, the others then run in parallel
  first=${CONFIGS%% *}
  build_one "$first"
  export -f build_one dir_of; export HERE CPUS S
  echo "$CONFIGS" | tr ' ' '\n' | grep -v "^$first\$" | xargs -P "$BUILD_JOBS" -I{} bash -c 'build_one {}'
fi
for c in $CONFIGS; do d=$(dir_of "$c"); [ -x "$d/obj/Vtb" ] || { echo "no model for $c ($d)"; fail=1; }; done

fkey() { echo "$1$(echo "$2" | tr -d ' +=')" | tr ':' '_'; }

# ---- the job list: <label> <dir> <args...>
JL=$S/jobs.txt; : > "$JL"
for c in $CONFIGS; do
  d=$(dir_of "$c")
  echo "$d.clean $d +SEED=1 +NOPS=$NOPS" >> "$JL"
  echo "$d.pbclean $d +SEED=1 +NOPS=$NOPS +REFPB=1" >> "$JL"
  if [ "${SKIP_SWEEP:-0}" != 1 ]; then
    for s in $(seq 1 "$SEEDS"); do
      echo "$d.seed$s $d +SEED=$s +NOPS=$NOPS +WRPCT=$((30 + (s * 7) % 50)) +ROWS=$((2 + s % 5)) +COLS=$((2 + s % 6)) $([ $((s % 4)) = 0 ] && echo +REFPB=1) $([ $((s % 3)) = 0 ] && echo +AUTOPRE=1)" >> "$JL"
    done
  fi
done
nf=0
if [ "${SKIP_FAULTS:-0}" != 1 ]; then
  while IFS='|' read -r knob rule cfg extra; do
    [ -z "$knob" ] && continue
    d=$(dir_of "$cfg")
    # the knob's own plusargs first: the first occurrence of a plusarg wins; low locality (6 rows) so that the row-miss limits bind
    echo "$d.f_$(fkey "$knob" "$extra") $d $extra +SEED=$((0x5eed % 1000 + nf)) +NOPS=$FNOPS +PHYUPD=0 +ROWS=6 +COLS=8 +MCFAULT=$knob" >> "$JL"
    nf=$((nf+1))
  done <<< "$FAULTS"
  # a Short fault must fire on EVERY seed (it is a property of the controller stimulus, not of the traffic): FSEEDS more seeds each, SEEDS for tRAS
  while IFS='|' read -r knob rule cfg extra; do
    case "$knob" in short:tccd) continue;; short:*) ;; *) continue;; esac
    n=$FSEEDS; [ "$knob" = short:tras ] && n=$SEEDS
    d=$(dir_of "$cfg")
    for s in $(seq 1 "$n"); do
      echo "$d.fs_$(fkey "$knob" "$extra")_s$s $d $extra +SEED=$s +NOPS=$FNOPS +PHYUPD=0 +ROWS=$((2 + s % 5)) +COLS=$((2 + s % 6)) +MCFAULT=$knob" >> "$JL"
    done
  done <<< "$FAULTS"
  for cfg in $CASCADE_CFGS; do d=$(dir_of "$cfg"); echo "$d.f_cascade $d +SEED=77 +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=short:tccd" >> "$JL"; done
  for cfg in $A $B $C; do
    d=$(dir_of "$cfg")
    echo "$d.f_ctl $d +SEED=5 +NOPS=$FNOPS +PHYUPD=0 +ROWS=6 +COLS=8 +MCFAULT=none" >> "$JL"
    echo "$d.f_ctl_idle $d +SEED=5 +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=none +IDLE=60000" >> "$JL"
    echo "$d.f_ctl_pb $d +SEED=5 +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=none +REFPB=1 +PBBATCH=4" >> "$JL"
    echo "$d.f_ctl_np $d +SEED=5 +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=none +MAXPOST=0" >> "$JL"
    echo "$d.f_ctl_ap $d +SEED=5 +NOPS=$FNOPS +PHYUPD=0 +MCFAULT=none +AUTOPRE=1" >> "$JL"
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
  pass=$(grep -c '^LPDDR4MC-E2E: PASS' "$log")
  dv=$(grep -m1 '^DFI VIOLATIONS:' "$log")
  dd=$(grep -m1 '^DFI DEVICE VIOLATIONS:' "$log")
  sb=$(grep -m1 '^LPDDR4MC SB sent' "$log")
  sw=$(echo "$sb" | sed -n 's/.*writes \([0-9]*\) reads.*/\1/p')
  sr=$(echo "$sb" | sed -n 's/.*reads \([0-9]*\)).*/\1/p')
  cw=$(grep -m1 '^DFIPHY STATS' "$log" | sed -n 's/.* writes \([0-9]*\) reads.*/\1/p')
  cr=$(grep -m1 '^DFIPHY STATS' "$log" | sed -n 's/.* reads \([0-9]*\)$/\1/p')
  sub=$(grep -m1 '^LPDDR4MC STATS' "$log" | sed -n 's/.* submitted \([0-9]*\) naks.*/\1/p')
  ref=$(grep -m1 '^LPDDR4MC STATS' "$log" | awk '{for(i=1;i<=NF;i++){if($i=="refabs"||$i=="refpbs")s+=$(i+1)}print s+0}')
  if [ "$pass" = 1 ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && [ "$dd" = "DFI DEVICE VIOLATIONS: 0" ] && [ "${sub:-0}" = "$nops" ] && [ "${cw:-x}" = "${sw:--}" ] && [ "${cr:-x}" = "${sr:--}" ] && [ "${cw:-0}" -gt 0 ] && [ "${cr:-0}" -gt 0 ] && [ "${ref:-0}" -gt 0 ]; then
    echo "OK writes $cw reads $cr refreshes $ref"
  else
    echo "BAD pass=$pass '$dv' '$dd' submitted=$sub (want $nops) dfi-writes=$cw sb-writes=$sw dfi-reads=$cr sb-reads=$sr refreshes=$ref"
  fi
}

total_clean=0; total_sweep=0; sweep_ok=0
for c in $CONFIGS; do
  d=$(dir_of "$c")
  label="LPDDR4 $c"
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
    d=$(dir_of "$cfg"); log=$d.f_$(fkey "$knob" "$extra").log
    nf=$((nf+1))
    got=$(dev_rules "$log")
    dv=$(grep -m1 '^DFI VIOLATIONS:' "$log")
    fin=$(grep -c '^LPDDR4MC-E2E:' "$log"); to=$(grep -c 'TIMEOUT' "$log")
    if [ "$got" = "$rule" ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && [ "$fin" = 1 ] && [ "$to" = 0 ]; then
      nok=$((nok+1)); echo "fault $knob ($cfg $extra): caught by exactly [$got]; $dv"
    else
      echo "fault $knob ($cfg $extra): FAILED: device rules [$got] want [$rule]; '$dv'; finished=$fin timeouts=$to (see $log)"; fail=1
    fi
  done <<< "$FAULTS"
  # the multi-seed Short runs: every one caught by exactly its own rule
  nfs=0; nfsok=0
  while IFS='|' read -r knob rule cfg extra; do
    case "$knob" in short:tccd) continue;; short:*) ;; *) continue;; esac
    n=$FSEEDS; [ "$knob" = short:tras ] && n=$SEEDS
    d=$(dir_of "$cfg")
    for s in $(seq 1 "$n"); do
      log=$d.fs_$(fkey "$knob" "$extra")_s$s.log; nfs=$((nfs+1))
      got=$(dev_rules "$log"); dv=$(grep -m1 '^DFI VIOLATIONS:' "$log")
      fin=$(grep -c '^LPDDR4MC-E2E:' "$log"); to=$(grep -c 'TIMEOUT' "$log")
      if [ "$got" = "$rule" ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && [ "$fin" = 1 ] && [ "$to" = 0 ]; then nfsok=$((nfsok+1))
      else echo "fault $knob seed $s ($cfg $extra): FAILED: device rules [$got] want [$rule]; '$dv'; finished=$fin timeouts=$to (see $log)"; fail=1; fi
    done
  done <<< "$FAULTS"
  echo "Short faults over seeds ($FSEEDS seeds each, tRAS $SEEDS): $nfsok/$nfs runs caught by exactly their own rule"
  # tCCD: one clock short overlaps two bursts on the data bus, so the strobe / data path rules fire too; pinned as the cascade it is
  for cfg in $CASCADE_CFGS; do
    d=$(dir_of "$cfg"); log=$d.f_cascade.log; got=$(dev_rules "$log"); nf=$((nf+1))
    bad_rules=""
    for r in $(echo "$got" | tr ',' ' '); do case " $CASCADE_OK " in *" $r "*) ;; *) bad_rules="$bad_rules $r";; esac; done
    if echo ",$got," | grep -q ',tCCD,' && [ -z "$bad_rules" ] && [ "$(grep -c '^LPDDR4MC-E2E:' "$log")" = 1 ] && ! grep -q TIMEOUT "$log"; then
      nok=$((nok+1)); echo "fault short:tccd ($cfg): caught by tCCD, with the data bus overlap it causes [$got] (not isolable by construction: tCCD = the bus time of one burst)"
    else echo "fault short:tccd ($cfg): FAILED: [$got] unexpected [$bad_rules]"; fail=1; fi
  done
  # controls: the traffic of every fault run without a fault must be silent
  nc=0; nco=0
  for cfg in $A $B $C; do
    d=$(dir_of "$cfg")
    for k in f_ctl f_ctl_idle f_ctl_pb f_ctl_np f_ctl_ap; do
      log=$d.$k.log; nc=$((nc+1))
      dd=$(grep -m1 '^DFI DEVICE VIOLATIONS:' "$log"); dv=$(grep -m1 '^DFI VIOLATIONS:' "$log")
      if [ "$dd" = "DFI DEVICE VIOLATIONS: 0" ] && [ "$dv" = "DFI VIOLATIONS: 0" ] && grep -q '^LPDDR4MC-E2E: PASS' "$log"; then nco=$((nco+1)); else echo "control $cfg $k: FAILED: '$dd' '$dv'"; fail=1; fi
    done
  done
  echo "controls (no fault): $nco/$nc silent, as they must be"
  echo "fault isolation: $nok/$nf knobs caught by exactly their own rule"
  [ "$nok" = "$nf" ] || fail=1
fi
echo "E2E-LPDDR4MC: $total_clean clean runs, $sweep_ok/$total_sweep sweep runs clean"
[ $fail = 0 ] && echo "E2E-LPDDR4MC: ALL PASS" || echo "E2E-LPDDR4MC: FAILURES"
exit $fail
