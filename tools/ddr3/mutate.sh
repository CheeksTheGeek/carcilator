#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the DDR3 timing checker (crates/ddr3/src/mutation.rs). For every limit in mutation-targets.txt and each direction (+1 / -1 nCK/ps)
# it runs the CHK suite (stage 1), and when it passes the whole test suite (stage 2), with DDR3_MUTATE set, and records killed / survived / na
# (the limit was never applied in any test: the marker file DDR3_MUTATE_MARK stayed absent).
#
#   tools/ddr3/mutate.sh <out.tsv> [targets.txt] [worker core list, default "1 2"]
#   CARGO_TARGET_DIR must point outside the repository. Output: label, spec, delta, status, killed-by.
set -u
OUT=$(realpath -m "${1:?out file}")
TARGETS=$(realpath -m "${2:-$(dirname "$0")/mutation-targets.txt}")
[ -s "$TARGETS" ] || { echo "no targets file: $TARGETS"; exit 1; }
CORES=${3:-"1 2"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"

cd "$(dirname "$0")/../.."
python3 -I tools/ddr3/gen_mutation_targets.py --check || exit 1
declare -A BIN
while read -r path; do
  n=$(basename "$path"); n=${n%%-*}; BIN[$n]=$path
done < <(cargo test -p ddr3 --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ "${#BIN[@]}" -ge 4 ] || { echo "no test binaries"; exit 1; }

# run <core> <spec> <binary-name> [test filter...]; appends failing test names to RES; sets APPLIED=1 when the marker fired
run() {
  local core=$1 spec=$2 b=$3; shift 3
  local args=("$@")
  [ $# -gt 0 ] && args+=(--exact)
  local out rc
  rm -f "$MARK.$core"
  out=$(DDR3_MUTATE="$spec" DDR3_MUTATE_MARK="$MARK.$core" prlimit --as=8589934592 -- timeout 600 taskset -c "$core" "${BIN[$b]}" --test-threads=1 "${args[@]}" 2>&1)
  rc=$?
  [ $rc != 0 ] && ! grep -q '\.\.\. FAILED' <<<"$out" && RES+="$b::exit$rc"$'\n'
  [ -e "$MARK.$core" ] && APPLIED=1
  RES+=$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | sed 's/test \(.*\) \.\.\. FAILED/\1/' | sed "s/^/$b::/")$'\n'
}

one() {
  local core=$1 label=$2 spec=$3 delta=$4
  local full="$spec:$delta"
  case $spec in
    param:*) full="${spec}:$delta" ;;
    rule:*|lit:*) full="${spec}:$delta" ;;
  esac
  APPLIED=0; RES=""
  local k
  run "$core" "$full" chk chk_every_core_rule
  k=$(grep -v '^$' <<<"$RES")
  if [ -n "$k" ]; then echo -e "$label\t$full\tkilled\t$(tr '\n' ' ' <<<"$k")"; return; fi
  RES=""
  for b in "${!BIN[@]}"; do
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
rows=$(grep -c . "$OUT"); echo "mutants recorded: $rows"
[ "$rows" -gt 0 ] || { echo "no result rows"; exit 1; }
