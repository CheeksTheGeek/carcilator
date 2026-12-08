#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E gate of the Agilex 5 / Agilex 7 M-Series EMIF shells (DDR4, DDR5, LPDDR5 and LPDDR4) and of the Agilex 7 F/I-Series Avalon-MM shell (agx7fi_ddr4) under Carcilator.
#   1. each generated shell's ports against the guide's port table, both directions (check_ports.py)
#   2. build (tools/agilexemif/build.sh): shell + controller foreign core + DRAM models (DDR4) + tb_agilex.sv (the SV reference)
#   3. clean runs (`AGXREF: PASS`, `AGX: PASS (0 violations)`, 0 MIG / DFI / device violations); a reserved-burst directed run
#   4. fault runs (tools/agilexemif/faults.txt): the Rust port monitor must report EXACTLY the fault's rule id; a shell fault must also fail the SV reference
#      (AGXREF: FAIL), a master fault must leave it passing (the shell does what it is defined to do on the illegal request)
#   5. seed sweep: SEEDS seeds (default 20) of the clean run per configuration
# Usage: tools/agilexemif/run_all.sh <scratch dir> [config ...]     (default: all eight)
# Env: POOL (taskset cpus, default 3-10), JOBS (default 6), SEEDS, NOPS (default 150), SKIP_BUILD=1 (reuse <scratch>/<config>: give the SAME scratch dir), CARC_TAG
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$(mkdir -p "$1" && cd "$1" && pwd); shift
CONFIGS=${*:-"agx5_ddr4 agx5_ddr5 agx5_lpddr5 agx5_lpddr4 agx7m_ddr4 agx7m_ddr5 agx7m_lpddr5 agx7fi_ddr4"}
POOL=${POOL:-3-10}
JOBS=${JOBS:-6}
SEEDS=${SEEDS:-20}
NOPS=${NOPS:-150}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/agilexemif/tmp}
fail=0
say() { echo "$@"; }
tot_runs=0

for cfg in $CONFIGS; do
  say "=================== $cfg"
  # fam: the token of faults.txt's family column (F: Agilex 7 F/I-Series, never a substring of the AXI families' 5 / 7 / 57); DF: the index of the DataFlip shell fault
  case $cfg in agx5_*) fam=5; pre=AGX5; DF=13;; agx7fi_*) fam=F; pre=AGX7FI; DF=7;; *) fam=7; pre=AGX7M; DF=13;; esac
  case $cfg in *_ddr4) mem=4;; *) mem=5;; esac
  D=$S/$cfg; mkdir -p "$D"
  python3 -I "$HERE/tools/agilexemif/gen_shell.py" "$cfg" -o "$D/ports_check.sv" && python3 -I "$HERE/tools/agilexemif/check_ports.py" "$D/ports_check.sv" "$cfg" || fail=1
  [ "$cfg" = agx5_lpddr4 ] && { python3 -I "$HERE/tools/agilexemif/check_guide.py" LPDDR4 "$D/ports_check.sv" || fail=1; }
  [ "$cfg" = agx7fi_ddr4 ] && { python3 -I "$HERE/tools/agilexemif/check_guide.py" FI "$D/ports_check.sv" || fail=1; }
  if [ "${SKIP_BUILD:-0}" != 1 ] || [ ! -x "$D/obj/Vtb" ]; then
    CARC_TAG=${CARC_TAG:-agilexemif} CPUS=${POOL%%-*} timeout 5400 "$HERE/tools/agilexemif/build.sh" "$cfg" "$D" > "$D.build.log" 2>&1 || { say "BUILD FAILED (see $D.build.log)"; fail=1; continue; }
  fi
  V=$D/obj/Vtb
  extra=""; [ $mem = 4 ] && extra="+DDR4_PATH=fast +DDR4_UNINIT=zero"
  J=$D/jobs.txt; : > "$J"
  echo "clean +NOPS=$NOPS +SEED=1 $extra" >> "$J"
  [ $mem = 4 ] && echo "clean_composed +NOPS=$((NOPS / 2)) +SEED=2 +DDR4_UNINIT=zero" >> "$J"
  # resv: the directed reserved-burst run of the AXI families; on the F/I-Series the data masking disabled configuration (even addresses, full byteenables)
  if [ $fam = F ]; then echo "resv +NOPS=$NOPS +SEED=3 +NODM=1 +AGX_DM=0 $extra" >> "$J"; else echo "resv +NOPS=$NOPS +SEED=3 +RESV=1 +AGX_ALLOW=BTYPE-1 $extra" >> "$J"; fi
  while read -r kind n rule name fams args; do
    case $kind in '#'*|'') continue;; esac
    case $fams in *$fam*) ;; *) continue;; esac
    # args: comma separated plusargs. The first occurrence of a plusarg wins, so the fault's own arguments come before the default seed.
    a=""; for t in $(echo "$args" | tr ',' ' '); do
      case $t in -) ;; *) a="$a $t";; esac
    done
    if [ $kind = D ]; then echo "fD$n +NOPS=$NOPS $a +SEED=1 +AGX_FAULT=$n $extra" >> "$J"; else echo "fM$n +NOPS=$NOPS $a +SEED=1 +MFAULT=$n $extra" >> "$J"; fi
  done < "$HERE/tools/agilexemif/faults.txt"
  # DataFlip (D13) at every seed: the monitor attributes a mismatch only to a strobe violation it can prove (chk.rs), whatever the stimulus
  for seed in $(seq 1 "$SEEDS"); do echo "fD13s$seed +NOPS=$NOPS +SEED=$seed +AGX_FAULT=$DF $extra" >> "$J"; done
  for seed in $(seq 1 "$SEEDS"); do echo "sweep$seed +NOPS=$NOPS +SEED=$seed $extra" >> "$J"; done
  sed -i "s/ *\$//" "$J"
  cat > "$D/run_job.sh" <<EOF
#!/bin/bash
label=\$1; shift
cd "$D" && timeout 3600 taskset -c $POOL prlimit --as=\$((16 * 1024 * 1024 * 1024)) -- "$V" "\$@" > "$D/run_\$label.log" 2>&1
echo "rc \$?" >> "$D/run_\$label.log"
EOF
  chmod +x "$D/run_job.sh"; rm -f "$D"/run_*.log
  xargs -a "$J" -P "$JOBS" -L1 "$D/run_job.sh"
  say "ran $(wc -l < "$J") jobs"
  tot_runs=$((tot_runs + $(wc -l < "$J")))

  clean_ok() { # <label>
    local l=$D/run_$1.log
    grep -q '^AGXREF: PASS' "$l" && grep -q '^AGX: PASS (0 violations)' "$l" || return 1
    ! grep -q '^AGX: VIOLATION' "$l" || return 1
    if [ $mem = 4 ]; then grep -q '^MIG VIOLATIONS: 0' "$l" && grep -q '^DFI VIOLATIONS: 0' "$l"; else grep -q 'DFI VIOLATIONS: 0' "$l" && grep -q 'DEVICE VIOLATIONS: 0' "$l"; fi
  }
  for l in clean resv; do
    if clean_ok $l; then say "$l: $(grep -m1 '^AGXREF: PASS' "$D/run_$l.log"); $(grep -m1 '^AGX STATS' "$D/run_$l.log" | cut -c1-160)"; else say "$l: FAILED (see $D/run_$l.log)"; fail=1; fi
  done
  if [ $mem = 4 ]; then clean_ok clean_composed && say "clean_composed: $(grep -m1 '^AGXREF: PASS' "$D/run_clean_composed.log")" || { say "clean_composed FAILED"; fail=1; }; fi
  say "-- fault runs: the monitor must report exactly the rule"
  nf=0
  while read -r kind n rule name fams args; do
    case $kind in '#'*|'') continue;; esac
    case $fams in *$fam*) ;; *) continue;; esac
    l=$D/run_f$kind$n.log
    got=$(sed -n 's/^AGX RULES: *//p' "$l" | head -1)
    sv=$(grep -c '^AGXREF: FAIL' "$l"); svp=$(grep -c '^AGXREF: PASS' "$l")
    nf=$((nf + 1))
    ok=0
    if [ "$got" = "$pre-$rule" ]; then
      if [ $kind = D ] && [ "$sv" -gt 0 ]; then ok=1; fi
      if [ $kind = M ] && [ "$svp" -gt 0 ]; then ok=1; fi
    fi
    if [ $ok = 1 ]; then say "fault $kind$n $name: monitor $got; SV reference $([ $kind = D ] && echo failed || echo passed)"; else say "fault $kind$n $name: WRONG: monitor '$got' want '$pre-$rule'; SV reference fail=$sv pass=$svp (see $l)"; fail=1; fi
  done < "$HERE/tools/agilexemif/faults.txt"
  say "fault runs: $nf"
  df=0; dff=0
  for seed in $(seq 1 "$SEEDS"); do
    df=$((df + 1)); l=$D/run_fD13s$seed.log
    got=$(sed -n 's/^AGX RULES: *//p' "$l" | head -1)
    if [ "$got" != "$pre-DATA-1" ] || ! grep -q '^AGXREF: FAIL' "$l"; then say "DataFlip seed $seed: WRONG: monitor '$got' (see $l)"; dff=$((dff + 1)); fi
  done
  say "DataFlip sweep: $df seeds, $dff wrong"
  [ "$dff" = 0 ] || fail=1
  sw=0; swf=0
  for seed in $(seq 1 "$SEEDS"); do sw=$((sw + 1)); clean_ok sweep$seed || { say "seed $seed: FAILED (see $D/run_sweep$seed.log)"; swf=$((swf + 1)); }; done
  say "sweep: $sw seeds, $swf failed"
  [ "$swf" = 0 ] || fail=1
done
say "total runs: $tot_runs"
[ $fail = 0 ] && say "ALL PASS" || say "SOME FAILED"
exit $fail
