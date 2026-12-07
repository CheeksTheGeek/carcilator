#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the LPDDR6 timing checker (crates/lpddr6/src/mutation.rs). For every limit in mutation-targets.txt and both directions (+1 / -1 nCK, or
# +1 / -1 ns / tCK / unit for literals) it runs the whole test suite with LPDDR6_MUTATE set and records killed (a test failed), survived (everything
# passed although the mutated limit was exercised) or na (the offset never moved the limit past an even command slot or the limit was never evaluated).
#
#   tools/lpddr6/mutate.sh <out.tsv> [targets.txt] [parallel jobs, default 8]
#   CARGO_TARGET_DIR must point outside the repository; run under taskset by the caller. Output: label, spec, status, failing tests.
set -u
OUT=${1:?out file}
TARGETS=${2:-$(dirname "$0")/mutation-targets.txt}
JOBS=${3:-8}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
cd "$(dirname "$0")/../.."
ALLBINS=$(cargo test -p lpddr6 --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ -n "$ALLBINS" ] || { echo "no test binaries"; exit 1; }
export ALLBINS
TMP=${TMPDIR:-/mnt/bulk/carc-scratch-models/lp6}/mut.$$
mkdir -p "$TMP"
export TMP

one() { # label spec delta
  local label=$1 spec=$2 delta=$3 full="$2:$3" mark res="" b out rc
  mark="$TMP/mark.$label.$delta"; mark=${mark//[^A-Za-z0-9_.\/-]/_}
  rm -f "$mark"
  for b in $ALLBINS; do
    out=$(LPDDR6_MUTATE="$full" LPDDR6_MUTATE_MARK="$mark" timeout 900 "$b" --test-threads=1 2>&1); rc=$?
    if [ $rc != 0 ]; then
      f=$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | sed 's/test \(.*\) \.\.\. FAILED/\1/' | tr '\n' ' ')
      res+="$(basename "$b" | sed 's/-[0-9a-f]*$//')::${f:-exit$rc} "
    fi
  done
  if [ -n "$res" ]; then echo -e "$label\t$full\tkilled\t$res"
  elif [ -e "$mark" ]; then echo -e "$label\t$full\tsurvived\t"
  else echo -e "$label\t$full\tna\t"; fi
}
export -f one

: >"$OUT"
while IFS='|' read -r label spec; do
  case $label in '#'*|'') continue ;; esac
  for d in +1 -1; do echo "$label $spec $d"; done
done <"$TARGETS" | xargs -P "$JOBS" -L1 bash -c 'one "$0" "$1" "$2"' >>"$OUT"
sort -o "$OUT" "$OUT"
rm -rf "$TMP"
echo "killed $(grep -c -P '\tkilled\t' "$OUT"), survived $(grep -c -P '\tsurvived\t' "$OUT"), na $(grep -c -P '\tna\t' "$OUT")"
