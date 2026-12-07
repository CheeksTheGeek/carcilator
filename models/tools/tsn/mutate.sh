#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the tsn checkers (crates/tsn/src/mutation.rs). For every target of mutation-targets.txt (generated from the source by gen_mutation_targets.py: every numeric
# limit read through lim() / within(), every rule id) it runs every test binary of the tsn crate built with --features mutation, with TSN_MUTATE set:
#   lim|KEY   KEY + 1 and KEY - 1 (the unit of the limit: ps for the timing limits, octets, bit times, headers, blocks or messages for the others)
#   off|ID    the rule ID never reports
# and records killed (a test failed) / survived (the mutated value was consulted and nothing failed) / na (the mutated value was never consulted: not reached by any test).
# Output: label, spec, status, killed-by. Survivors and n/a rows have to be explained by hand (docs/ref/tsn/README.md, "Mutation").
#
#   tools/tsn/mutate.sh <out.tsv> [worker core list, default "2 3"]      (ONLY=<regex> limits the run to the matching target keys)
#   CARGO_TARGET_DIR must point outside the repository. DELTAS="+1 -1" overrides the directions of the lim targets.
set -u
OUT=${1:?out file}
CORES=${2:-"2 3"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"

cd "$(dirname "$0")/../.."
python3 -I tools/tsn/gen_mutation_targets.py --check || exit 1
TARGETS=tools/tsn/mutation-targets.txt
declare -A BIN
while read -r path; do
  n=$(basename "$path"); n=${n%%-*}; BIN[$n]=$path
done < <(cargo test -p tsn --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ "${#BIN[@]}" -ge 3 ] || { echo "no test binaries (${#BIN[@]})"; exit 1; }

MARK=$OUT.mark
one() {
  local core=$1 label=$2 spec=$3
  local failed="" applied=0 b out rc
  rm -f "$MARK.$core"
  for b in "${!BIN[@]}"; do
    out=$(TSN_MUTATE="$spec" TSN_MUTATE_MARK="$MARK.$core" prlimit --as=8589934592 -- timeout 600 taskset -c "$core" "${BIN[$b]}" --test-threads=1 2>&1)
    rc=$?
    if [ $rc != 0 ]; then
      f=$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | sed 's/test \(.*\) \.\.\. FAILED/\1/' | sed "s/^/$b::/" | tr '\n' ' ')
      [ -z "$f" ] && f="$b::exit$rc "
      failed+="$f"
    fi
  done
  [ -e "$MARK.$core" ] && applied=1
  if [ -n "$failed" ]; then echo -e "$label\t$spec\tkilled\t$failed"
  elif [ $applied = 1 ]; then echo -e "$label\t$spec\tsurvived\t"
  else echo -e "$label\t$spec\tna\t"; fi
}

worker() {
  local core=$1 idx=$2 n=$3 i=0 kind key d
  while IFS='|' read -r kind key; do
    case $kind in '#'*|'') continue ;; esac
    # ONLY=<regex>: only the targets whose key matches (re-running the survivors of an earlier run)
    [[ "$key" =~ ${ONLY:-.} ]] || continue
    if [ "$kind" = lim ]; then
      for d in ${DELTAS:-+1 -1}; do
        if [ $((i % n)) = "$idx" ]; then one "$core" "$key" "lim:$key:$d" >>"$OUT.$idx"; fi
        i=$((i + 1))
      done
    else
      if [ $((i % n)) = "$idx" ]; then one "$core" "$key" "off:$key" >>"$OUT.$idx"; fi
      i=$((i + 1))
    fi
  done <"$TARGETS"
}

set -- $CORES
N=$#
: >"$OUT"
idx=0
for c in $CORES; do : >"$OUT.$idx"; worker "$c" "$idx" "$N" & idx=$((idx + 1)); done
wait
sort "$OUT".[0-9]* >"$OUT"
rm -f "$OUT".[0-9]* "$MARK".*
echo "targets: $(grep -c . "$OUT"); killed: $(grep -c -P '\tkilled\t' "$OUT"); survived: $(grep -c -P '\tsurvived\t' "$OUT"); na: $(grep -c -P '\tna\t' "$OUT")"
