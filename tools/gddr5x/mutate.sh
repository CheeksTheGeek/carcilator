#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the GDDR5X timing checker (crates/gddr5x/src/mutation.rs). For every limit in mutation-targets.txt and each direction (+1 / -1 nCK or ps) it
# runs the test binaries (tests/chk.rs, tests/scenario.rs, tests/clamshell.rs) with GDDR5X_MUTATE set and records killed / survived / na (the limit was never
# applied in any tested configuration: the marker file named by GDDR5X_MUTATE_MARK was not written).
#
#   tools/gddr5x/mutate.sh <out.tsv> [targets.txt] [worker core list, default "1 2 3 4"]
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
done < <(taskset -c "${CORES%% *}" cargo test -j2 -p gddr5x --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ -n "${BIN[chk]:-}" ] && [ -n "${BIN[qdr]:-}" ] && [ -n "${BIN[scenario]:-}" ] && [ -n "${BIN[clamshell]:-}" ] || { echo "no test binaries"; exit 1; }

one() {
  local core=$1 label=$2 spec=$3 delta=$4
  local full="$spec:$delta" mark="$OUT.mark.$core" killed="" b out
  rm -f "$mark"
  for b in chk qdr scenario clamshell; do
    out=$(GDDR5X_MUTATE="$full" GDDR5X_MUTATE_MARK="$mark" timeout 900 taskset -c "$core" "${BIN[$b]}" --test-threads=2 2>&1)
    if grep -q '\.\.\. FAILED' <<<"$out"; then killed="$b"; break; fi
  done
  if [ -n "$killed" ]; then echo -e "$label\t$full\tkilled\t$killed"
  elif [ -e "$mark" ]; then echo -e "$label\t$full\tsurvived\t"
  else echo -e "$label\t$full\tna\t"; fi
}

worker() {
  local core=$1 idx=$2 n=$3 i=0
  while IFS='|' read -r label sense spec; do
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
