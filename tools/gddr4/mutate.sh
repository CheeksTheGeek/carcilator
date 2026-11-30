#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the GDDR4 timing checker (crates/gddr4/src/mutation.rs). For every limit in mutation-targets.txt and each direction (+1 / -1 nCK/ps) it
# runs the CHK + functional suites (the integration tests of crates/gddr4) with GDDR4_MUTATE set and records killed / survived / n/a (the limit was never
# applied in any tested configuration).
#
#   tools/gddr4/mutate.sh <out.tsv> [targets.txt] [worker core list, default "1 2 3 4"]
#   CARGO_TARGET_DIR must point outside the repository. Output: label, spec, delta, status, killed-by.
set -u
OUT=${1:?out file}
TARGETS=${2:-$(dirname "$0")/mutation-targets.txt}
CORES=${3:-"1 2 3 4"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
cd "$(dirname "$0")/../.."
declare -A BIN
while read -r path; do
  n=$(basename "$path"); n=${n%%-*}; BIN[$n]=$path
done < <(taskset -c "${CORES%% *}" cargo test -j2 -p gddr4 --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
SUITES="chk chk_data chk_power exact scenario scan matrix smoke"
for s in $SUITES; do [ -n "${BIN[$s]:-}" ] || { echo "no test binary for $s"; exit 1; }; done

one() {
  local core=$1 label=$2 spec=$3 delta=$4
  local full="$spec:$delta" mark="$OUT.mark.$core" killed="" b out
  rm -f "$mark"
  for b in $SUITES; do
    out=$(GDDR4_MUTATE="$full" GDDR4_MUTATE_MARK="$mark" timeout 900 taskset -c "$core" "${BIN[$b]}" --test-threads=1 2>&1)
    if grep -q '\.\.\. FAILED' <<<"$out"; then killed="$b"; break; fi
  done
  if [ -n "$killed" ]; then echo -e "$label\t$full\tkilled\t$killed"
  elif [ -e "$mark" ]; then echo -e "$label\t$full\tsurvived\t"
  else echo -e "$label\t$full\tna\t"; fi
}

worker() {
  local core=$1 idx=$2 n=$3 i=0
  while IFS='|' read -r label spec; do
    case $label in '#'*|'') continue ;; esac
    for delta in ${DELTAS:-+1 -1}; do
      if [ $((i % n)) = "$idx" ]; then one "$core" "$label" "$spec" "$delta" >>"$OUT.$idx"; fi
      i=$((i + 1))
    done
  done <"$TARGETS"
}

set -- $CORES
N=$#
: >"$OUT"
idx=0
for c in $CORES; do : >"$OUT.$idx"; worker "$c" "$idx" "$N" & idx=$((idx + 1)); done
wait
cat "$OUT".[0-9]* >"$OUT"
rm -f "$OUT".[0-9]* "$OUT".mark.*
