#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the HBM4 timing checker (crates/hbm4/src/mutation.rs). For every limit in mutation-targets.txt and each direction (+1 / -1
# half clock, ps or count) it runs the CHK suite (stage 1) and, when that passes, the other test suites (stage 2), with HBM4_MUTATE set, and
# records killed / survived / n/a (the limit does not exist in any tested configuration: the marker never fired).
#
#   tools/hbm4/mutate.sh <out.tsv> [targets.txt] [worker core list]
#   CARGO_TARGET_DIR must point outside the repository. Output: label, spec, delta, status, killed-by.
set -u
OUT=${1:?out file}
TARGETS=${2:-$(dirname "$0")/mutation-targets.txt}
CORES=${3:-"1 2 3 4 5 6 7 8"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"

cd "$(dirname "$0")/../.."
declare -A BIN
while read -r path; do
  n=$(basename "$path"); n=${n%%-*}; BIN[$n]=$path
done < <(taskset -c "${BUILD_CORES:-1-15,17-31}" cargo test -j2 -p hbm4 --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ "${#BIN[@]}" -ge 3 ] || { echo "no test binaries"; exit 1; }

# run <core> <spec> <binary-name> [test filter...]
run() {
  local core=$1 spec=$2 b=$3; shift 3
  local args=("$@")
  [ $# -gt 0 ] && args+=(--exact)
  local out rc
  rm -f "$MARK.$core"
  out=$(HBM4_MUTATE="$spec" HBM4_MUTATE_MARK="$MARK.$core" timeout 900 taskset -c "$core" "${BIN[$b]}" --test-threads=1 "${args[@]}" 2>&1)
  rc=$?
  [ $rc != 0 ] && ! grep -q '\.\.\. FAILED' <<<"$out" && RES+="$b::exit$rc"$'\n'
  [ -e "$MARK.$core" ] && APPLIED=1
  RES+=$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | sed 's/test \(.*\) \.\.\. FAILED/\1/' | sed "s/^/$b::/")$'\n'
}

one() {
  local core=$1 label=$2 spec=$3 delta=$4
  local full="$spec:$delta"
  APPLIED=0; RES=""
  local k
  run "$core" "$full" chk rule_cases
  k=$(grep -v '^$' <<<"$RES")
  if [ -z "$k" ]; then run "$core" "$full" chk unreachable_limits_are_silent_at_the_earliest_legal_position; k=$(grep -v '^$' <<<"$RES"); fi
  if [ -n "$k" ]; then echo -e "$label\t$full\tkilled\t$(tr '\n' ' ' <<<"$k")"; return; fi
  RES=""
  run "$core" "$full" chk rule_cases_at_other_rates
  k=$(grep -v '^$' <<<"$RES")
  if [ -n "$k" ]; then echo -e "$label\t$full\tkilled-stage2\t$(tr '\n' ' ' <<<"$k")"; return; fi
  RES=""
  for b in "${!BIN[@]}"; do
    [ "$b" = chk ] && continue
    run "$core" "$full" "$b"
  done
  k=$(grep -v '^$' <<<"$RES")
  if [ -n "$k" ]; then echo -e "$label\t$full\tkilled-stage2\t$(tr '\n' ' ' <<<"$k")"; return; fi
  if [ $APPLIED = 1 ]; then echo -e "$label\t$full\tsurvived\t"; else echo -e "$label\t$full\tna\t"; fi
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

MARK=$OUT.mark
set -- $CORES
N=$#
: >"$OUT"
idx=0
for c in $CORES; do : >"$OUT.$idx"; worker "$c" "$idx" "$N" & idx=$((idx + 1)); done
wait
cat "$OUT".[0-9]* >"$OUT"
rm -f "$OUT".[0-9]* "$MARK".*
