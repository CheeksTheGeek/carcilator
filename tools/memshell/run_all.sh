#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E gate of the Versal Soft DDR4 shell (PG353) under Carcilator.
#   1. the generated shell's ports against docs/ref/memshell/versal-soft-ddr4-ports.json, in both directions (check_ports.py, tested by test_check_ports.py)
#   2. build (tools/memshell/build_versal.sh): shell + DDR4 component models + the foreign controller core + tb_versal.sv (the SV reference)
#   3. clean runs, composed (pins + the DDR4 device models) and fast (+DDR4_PATH=fast): `V4REF: PASS` (the SV reference), `V4: PASS` (the Rust port monitor),
#      0 DDR4 / DFI / MIG violations, register compares made
#   4. fault runs +V4_FAULT=<n> (tools/memshell/versal_faults.txt): the Rust monitor must report EXACTLY the fault's rule, and the SV reference must fail
#   5. seed sweep: SEEDS seeds (default 20) of the whole bench on the fast path, COMPOSED_SEEDS (default 4) composed
# All runs are independent and run JOBS at a time on the CPUs of POOL (default 3-10).
# Usage: tools/memshell/run_all.sh <scratch dir>     Env: POOL, JOBS (default 6), SEEDS, COMPOSED_SEEDS, NOPS (default 300), SKIP_BUILD=1 (reuse <scratch>/v1: give the SAME scratch dir)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$(mkdir -p "$1" && cd "$1" && pwd)
POOL=${POOL:-3-10}
JOBS=${JOBS:-6}
SEEDS=${SEEDS:-20}
COMPOSED_SEEDS=${COMPOSED_SEEDS:-4}
NOPS=${NOPS:-300}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/memshell/tmp}
fail=0
say() { echo "$@"; }

python3 -I "$HERE/tools/memshell/gen_shell.py" versal_x72_axi -o "$S/ports_check.sv" && python3 -I "$HERE/tools/memshell/check_ports.py" "$S/ports_check.sv" versal_x72_axi || fail=1
python3 -I "$HERE/tools/memshell/test_check_ports.py" > "$S/test_check_ports.log" 2>&1 && say "test_check_ports: OK ($(grep -c detected "$S/test_check_ports.log") damages detected)" || { say "test_check_ports FAILED"; fail=1; }

if [ "${SKIP_BUILD:-0}" != 1 ] || [ ! -x "$S/v1/obj/Vtb" ]; then
  CARC_TAG=${CARC_TAG:-memshell} CPUS=${POOL%%-*} timeout 5400 "$HERE/tools/memshell/build_versal.sh" "$S/v1" > "$S/v1.build.log" 2>&1 || { say "BUILD FAILED (see $S/v1.build.log)"; exit 1; }
fi
V=$S/v1/obj/Vtb

# the job list: <label> <args...>
J=$S/jobs.txt
: > "$J"
echo "clean_fast +NOPS=$NOPS +SEED=1 +DDR4_PATH=fast" >> "$J"
echo "clean_composed +NOPS=$NOPS +SEED=1" >> "$J"
while read -r n rule name; do echo "fault$n +NOPS=60 +SEED=1 +DDR4_PATH=fast +V4_FAULT=$n" >> "$J"; done < "$HERE/tools/memshell/versal_faults.txt"
for seed in $(seq 1 "$SEEDS"); do echo "sweep_f$seed +NOPS=$NOPS +SEED=$seed +DDR4_PATH=fast" >> "$J"; done
for seed in $(seq 1 "$COMPOSED_SEEDS"); do echo "sweep_c$seed +NOPS=$((NOPS / 3)) +SEED=$seed" >> "$J"; done
NJ=$(wc -l < "$J")
cat > "$S/run_job.sh" <<EOF
#!/bin/bash
label=\$1; shift
cd "$S" && timeout 5400 taskset -c $POOL prlimit --as=\$((16 * 1024 * 1024 * 1024)) -- "$V" +DDR4_UNINIT=zero "\$@" > "$S/run_\$label.log" 2>&1
echo "rc \$?" >> "$S/run_\$label.log"
EOF
chmod +x "$S/run_job.sh"
rm -f "$S"/run_*.log
xargs -a "$J" -P "$JOBS" -L1 "$S/run_job.sh"
say "ran $NJ jobs"

clean_ok() { # <label> <fast|composed>
  local l=$S/run_$1.log
  grep -q '^V4REF: PASS' "$l" && grep -q '^V4: PASS (0 violations)' "$l" && grep -q '^MIG VIOLATIONS: 0' "$l" && ! grep -q '^V4: VIOLATION' "$l" && grep -q '^DFI VIOLATIONS: 0' "$l" || return 1
  [ "$2" = fast ] || grep -q '^DDR4 VIOLATIONS: 0' "$l"
}
say "== clean runs: the SV reference and the Rust port monitor must both pass, the register compares must have been made"
for mode in fast composed; do
  l=$S/run_clean_$mode.log
  cmp=$(sed -n 's/.*register compares \([0-9]*\) skipped.*/\1/p' "$l" | head -1)
  if clean_ok clean_$mode $mode && [ "${cmp:-0}" -gt 40 ]; then say "clean $mode: $(grep -m1 '^V4REF: PASS' "$l"); $(grep -m1 '^V4 STATS' "$l" | cut -c1-200)"; else say "clean $mode: FAILED (see $l)"; fail=1; fi
done

say "== fault runs (+V4_FAULT=n, fast path): the Rust monitor must name exactly the fault's rule, the SV reference must fail"
nf=0
while read -r n rule name; do
  l=$S/run_fault$n.log
  got=$(grep -o '^V4: VIOLATION V4-[A-Z0-9-]*' "$l" | awk '{print $3}' | sort -u | tr '\n' ' ')
  sv=$(grep -c '^V4REF: FAIL' "$l")
  nf=$((nf + 1))
  if [ "$got" = "$rule " ] && [ "$sv" -gt 0 ] && ! grep -q '^V4REF: PASS' "$l"; then say "fault $n $name: Rust monitor $got; SV reference failed ($sv lines)"; else say "fault $n $name: WRONG: Rust monitor '$got' want '$rule'; SV reference failures $sv (see $l)"; fail=1; fi
done < "$HERE/tools/memshell/versal_faults.txt"
[ "$nf" -ge 25 ] || { say "only $nf fault runs"; fail=1; }

say "== seed sweep: $SEEDS seeds fast, $COMPOSED_SEEDS seeds composed"
sw=0; swf=0
for seed in $(seq 1 "$SEEDS"); do sw=$((sw + 1)); clean_ok sweep_f$seed fast || { say "seed $seed (fast): FAILED (see $S/run_sweep_f$seed.log)"; swf=$((swf + 1)); }; done
for seed in $(seq 1 "$COMPOSED_SEEDS"); do sw=$((sw + 1)); clean_ok sweep_c$seed composed || { say "seed $seed (composed): FAILED (see $S/run_sweep_c$seed.log)"; swf=$((swf + 1)); }; done
say "sweep: $sw runs, $swf failed"
[ "$swf" = 0 ] || fail=1
[ $fail = 0 ] && say "ALL PASS" || say "SOME FAILED"
exit $fail
