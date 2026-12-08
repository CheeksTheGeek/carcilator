#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E gate of the Versal NoC DDRMC user refresh shell (PG313 Table 14) under Carcilator.
#   1. the generated shell's ports against Table 14 of the guide's text extract, both directions (check_uref_ports.py, with --selftest: 5 damages)
#   2. build (tools/memshell/build_uref.sh)
#   3. a clean run: `URREF: PASS` (the SV reference on the ports) and `UR: PASS (0 violations)` (the Rust monitor, rules UR-1..13), handshakes made
#   4. one run per fault (tools/memshell/uref_faults.txt): the Rust monitor must report EXACTLY the fault's rule; the SV reference must fail when the rule is visible on the ports
#   5. seed sweep: SEEDS seeds (default 20) of the clean run
# Usage: tools/memshell/run_uref.sh <scratch dir>     Env: POOL (default 3-10), JOBS (default 6), SEEDS, CYCLES (default 45000), SKIP_BUILD=1 (reuse <scratch>/u1: give the SAME scratch dir)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$(mkdir -p "$1" && cd "$1" && pwd)
POOL=${POOL:-3-10}
JOBS=${JOBS:-6}
SEEDS=${SEEDS:-20}
CYCLES=${CYCLES:-45000}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/memshell/tmp}
fail=0
say() { echo "$@"; }

python3 -I "$HERE/tools/memshell/gen_shell.py" versal_noc_uref -o "$S/ports_check.sv" && python3 -I "$HERE/tools/memshell/check_uref_ports.py" "$S/ports_check.sv" --selftest || fail=1
if [ "${SKIP_BUILD:-0}" != 1 ] || [ ! -x "$S/u1/obj/Vtb" ]; then
  CARC_TAG=${CARC_TAG:-memshell} CPUS=${POOL%%-*} timeout 5400 "$HERE/tools/memshell/build_uref.sh" "$S/u1" > "$S/u1.build.log" 2>&1 || { say "BUILD FAILED (see $S/u1.build.log)"; exit 1; }
fi
V=$S/u1/obj/Vtb
J=$S/jobs.txt
: > "$J"
echo "clean +SEED=1 +CYCLES=$CYCLES" >> "$J"
while read -r n rule name svfail; do echo "fault$n +SEED=1 +CYCLES=$CYCLES +UR_FAULT=$n" >> "$J"; done < "$HERE/tools/memshell/uref_faults.txt"
for seed in $(seq 1 "$SEEDS"); do echo "sweep$seed +SEED=$seed +CYCLES=$CYCLES" >> "$J"; done
NJ=$(wc -l < "$J")
cat > "$S/run_job.sh" <<EOF
#!/bin/bash
label=\$1; shift
cd "$S" && timeout 1800 taskset -c $POOL prlimit --as=\$((16 * 1024 * 1024 * 1024)) -- "$V" "\$@" > "$S/run_\$label.log" 2>&1
echo "rc \$?" >> "$S/run_\$label.log"
EOF
chmod +x "$S/run_job.sh"
rm -f "$S"/run_*.log
xargs -a "$J" -P "$JOBS" -L1 "$S/run_job.sh"
say "ran $NJ jobs"

clean_ok() { local l=$S/run_$1.log; grep -q '^URREF: PASS' "$l" && grep -q '^UR: PASS (0 violations)' "$l" && ! grep -q '^UR: VIOLATION' "$l"; }
say "== clean run"
l=$S/run_clean.log
hs=$(sed -n 's/^UR STATS.*handshakes \([0-9]*\) refreshes \([0-9]*\).*/\1/p' "$l" | head -1)
if clean_ok clean && [ "${hs:-0}" -gt 100 ]; then say "clean: $(grep -m1 '^URREF: PASS' "$l"); $(grep -m1 '^UR STATS' "$l" | cut -c1-160)"; else say "clean: FAILED (see $l)"; fail=1; fi

say "== fault runs (+UR_FAULT=n): the Rust monitor must name exactly the fault's rule; the SV reference must fail when the rule is visible on the ports"
nf=0
while read -r n rule name svfail; do
  l=$S/run_fault$n.log
  got=$(grep -o '^UR: VIOLATION UR-[0-9]*' "$l" | awk '{print $3}' | sort -u | tr '\n' ' ')
  sv=$(grep -c '^URREF: FAIL' "$l")
  nf=$((nf + 1))
  ok=0
  if [ "$got" = "$rule " ]; then
    if [ "$svfail" = 1 ] && [ "$sv" -gt 0 ] && ! grep -q '^URREF: PASS' "$l"; then ok=1; fi
    if [ "$svfail" = 0 ] && grep -q '^URREF: PASS' "$l"; then ok=1; fi
  fi
  if [ $ok = 1 ]; then say "fault $n $name: Rust monitor $got; SV reference $([ "$svfail" = 1 ] && echo "failed ($sv lines)" || echo "passes (rule not on the ports)")"; else say "fault $n $name: WRONG: Rust monitor '$got' want '$rule'; SV reference failures $sv (see $l)"; fail=1; fi
done < "$HERE/tools/memshell/uref_faults.txt"
[ "$nf" -ge 13 ] || { say "only $nf fault runs"; fail=1; }

say "== seed sweep: $SEEDS seeds"
sw=0; swf=0
for seed in $(seq 1 "$SEEDS"); do sw=$((sw + 1)); clean_ok sweep$seed || { say "seed $seed: FAILED (see $S/run_sweep$seed.log)"; swf=$((swf + 1)); }; done
say "sweep: $sw runs, $swf failed"
[ "$swf" = 0 ] || fail=1
[ $fail = 0 ] && say "ALL PASS" || say "SOME FAILED"
exit $fail
