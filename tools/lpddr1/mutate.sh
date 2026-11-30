#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the LPDDR1 timing checker (crates/lpddr1/src/mutation.rs). For every limit in mutation-targets.txt and each delta of its unit
# ({+1, -1} picoseconds for a time limit, {+1, -1} clocks for a clock-count limit; both for a name used both ways) it runs the CHK suite (stage 1) and,
# when that passes, the other test suites (stage 2), with LPDDR1_MUTATE set, and records killed / killed-stage2 / survived / na (the limit is never
# evaluated by any test).
#
#   tools/lpddr1/mutate.sh <out.tsv> [targets.txt] [worker core list]
#   CARGO_TARGET_DIR must point outside the repository. Output per mutant: name, spec, status, killed-by.
set -u
OUT=${1:?out file}
TARGETS=${2:-$(dirname "$0")/mutation-targets.txt}
CORES=${3:-"1 2 3 4"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"

cd "$(dirname "$0")/../.."
declare -A BIN
while read -r path; do
  n=$(basename "$path"); n=${n%%-*}; BIN[$n]=$path
done < <(taskset -c 1-15,17-31 cargo test -j4 -p lpddr1 --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ -n "${BIN[chk]:-}" ] || { echo "no test binaries"; exit 1; }

# run <core> <spec> <binary>: sets FAILED (names) and APPLIED
run() {
  local core=$1 spec=$2 b=$3
  rm -f "$MARK.$core"
  local out
  out=$(LPDDR1_MUTATE="$spec" LPDDR1_MUTATE_MARK="$MARK.$core" timeout 900 taskset -c "$core" "${BIN[$b]}" --test-threads=1 2>&1)
  local rc=$?
  FAILED=$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | sed 's/test \(.*\) \.\.\. FAILED/\1/' | tr '\n' ' ')
  [ -z "$FAILED" ] && [ $rc != 0 ] && FAILED="exit$rc"
  [ -e "$MARK.$core" ] && APPLIED=1
}

one() {
  local core=$1 name=$2 spec=$3
  APPLIED=0
  run "$core" "$spec" chk
  if [ -n "$FAILED" ]; then echo -e "$name\t$spec\tkilled\tchk::$FAILED"; return; fi
  local k=""
  for b in exact features kat_tables api; do
    [ -n "${BIN[$b]:-}" ] || continue
    run "$core" "$spec" "$b"
    [ -n "$FAILED" ] && k+="$b::$FAILED"
  done
  if [ -n "$k" ]; then echo -e "$name\t$spec\tkilled-stage2\t$k"; return; fi
  if [ $APPLIED = 1 ]; then echo -e "$name\t$spec\tsurvived\t"; else echo -e "$name\t$spec\tna\t"; fi
}

worker() {
  local core=$1 idx=$2 n=$3 i=0
  while IFS='|' read -r name unit sites; do
    case $name in '#'*|'') continue ;; esac
    for delta in +1 -1; do
      if [ $((i % n)) = "$idx" ]; then one "$core" "$name" "$name:$delta" >>"$OUT.$idx"; fi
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
