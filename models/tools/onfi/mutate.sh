#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the ONFI checker: for every table limit the checker applies, offset the minimum (or maximum) by +1 and -1 ps; switch
# every rule off; run the rule tests with the mutated checker (env ONFI_MUTATE, feature `mutation`). A mutant is KILLED when a test
# binary fails, SURVIVED otherwise; every survivor must have a written equivalence argument in docs/ref/onfi/mutation-report.md.
# Usage: tools/onfi/mutate.sh [test-binary-prefix ...]      (default: every rule test binary: sdr_* ddr2_* nvddr_*)
# Covers SDR, NV-DDR2/3 (ONFI-D*, V8, V9) and NV-DDR (ONFI-N*, V10..V13) limits and rules.
# Env: LIMIT_ONLY (regex: mutate only the limits it matches), ID_RE (same for rule ids), CPUS (default 24-31), MUT_TIMEOUT (per test binary, default 300 s), OUT (results, default tools/onfi/mutation-results.tsv)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CPUS=${CPUS:-24-31}
MUT_TIMEOUT=${MUT_TIMEOUT:-300}
OUT=${OUT:-$HERE/tools/onfi/mutation-results.tsv}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/flash-onfi} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/flash-onfi/tmp} PATH=/root/.cargo/bin:$PATH
cd "$HERE" || exit 1
PFX=("$@")
if [ ${#PFX[@]} -eq 0 ]; then PFX=(sdr_rules ddr2_rules nvddr_rules sdr_extra sdr_func ddr2_func nvddr_func zq_odt training); fi
BINS=()
# the rule tests first (a mutant is almost always killed there), the slow functional tests last
LIST=$(taskset -c "$CPUS" cargo test --release -p onfi --features mutation --no-run 2>&1 | grep "Executable tests/")
for p in "${PFX[@]}"; do
  while IFS= read -r line; do
    case "$line" in *"tests/$p.rs"*) BINS+=("$(echo "$line" | sed 's/.*(\(.*\))/\1/')") ;; esac
  done <<< "$LIST"
done
PROBE=$(echo "$LIST" | grep "tests/limit_probe.rs" | sed 's/.*(\(.*\))/\1/')
[ ${#BINS[@]} -gt 0 ] || { echo "no test binaries found"; exit 1; }
echo "binaries: ${#BINS[@]}"
# table limits the checker applies: name:side (side = min | max)
# Names the checker reaches through spec.rs helpers (DQ setup / hold of a data input burst, tDSC / tRC absolute limits) are listed here.
EXTRA_LIMITS="tDS_relaxed (no training)
tDS_relaxed
tDS (no training)
tDS
tDH_relaxed (no training)
tDH_relaxed
tDH (no training)
tDH
tDSC(avg) or tDSC
tJITper(DQS)
tRC(avg) or tRC
tJITper(RE_n)"
LIMITS=$( { grep -ho '"t[A-Z][A-Za-z0-9 ()+_/]*"' crates/onfi/src/checker.rs crates/onfi/src/checker_ddr.rs crates/onfi/src/checker_nvddr.rs | tr -d '"'; echo "$EXTRA_LIMITS"; } | grep -v '^tCCS$' | grep -Ev "${LIMIT_SKIP:-^tCKWR$|^tRST$}" | grep -E "${LIMIT_ONLY:-.}" | sort -u)
IDS=$(grep -ho '"ONFI-[A-Z]*[0-9]*"' crates/onfi/src/checker.rs | tr -d '"' | grep -E "${ID_RE:-^ONFI-}" | sort -u)
: > "$OUT"
run_mutant() { # <spec>
  local spec=$1 b rc=0
  for b in "${BINS[@]}"; do
    ONFI_MUTATE="$spec" taskset -c "$CPUS" prlimit --as=$((8*1024*1024*1024)) -- timeout "$MUT_TIMEOUT" "$b" > /dev/null 2>&1 || { rc=1; break; }
  done
  if [ $rc -eq 1 ]; then printf '%s\tKILLED\n' "$spec" >> "$OUT"; else printf '%s\tSURVIVED\n' "$spec" >> "$OUT"; fi
}
# baseline: every binary passes unmutated
for b in "${BINS[@]}"; do
  taskset -c "$CPUS" prlimit --as=$((8*1024*1024*1024)) -- timeout "$MUT_TIMEOUT" "$b" > /dev/null 2>&1 || { echo "baseline FAILS: $b"; exit 1; }
done
while IFS= read -r n; do
  [ -z "$n" ] && continue
  for side in min max; do
    if ONFI_PROBE="$n:$side" "$PROBE" > /dev/null 2>&1; then
      for d in -1 1; do run_mutant "$n:$side:$d"; done
    else
      printf '%s:%s:*\tNA (the tables give no %s for this limit)\n' "$n" "$side" "$side" >> "$OUT"
    fi
  done
done <<< "$LIMITS"
[ -z "${LIMIT_ONLY:-}" ] && for d in -1 1; do run_mutant "tCCS:min:$d"; run_mutant "tRST:max:$d"; done
for id in $IDS; do run_mutant "off:$id:0"; done
echo "mutants: $(wc -l < "$OUT")  killed: $(grep -c KILLED "$OUT")  survived: $(grep -c SURVIVED "$OUT")"
