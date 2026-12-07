#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the LPDDR2 timing checker (crates/lpddr2/src/mutation.rs). For every limit in mutation-targets.txt and each direction
# (+1 / -1 nCK / ps) it runs the CHK suites (stage 1: test binaries named chk*), and when they all pass the whole test suite (stage 2),
# with LPDDR2_MUTATE set, and records killed / survived / n/a (the limit does not exist in any tested configuration: the marker file
# LPDDR2_MUTATE_MARK was never written).
#
#   tools/lpddr2/mutate.sh <out.tsv> [targets.txt] [worker core list, default "1 2"]
#   env: CARGO_TARGET_DIR (required, outside the repository), DELTAS (default "+1 -1"), LABEL_FILTER (grep -E on the label), PERMUT_TIMEOUT.
# Output: label, spec, delta, status (killed | killed-stage2 | survived | na), killed-by.
set -u
OUT=${1:?out file}
TARGETS=${2:-$(dirname "$0")/mutation-targets.txt}
CORES=${3:-"1 2"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/lpddr2}

cd "$(dirname "$0")/../.."
declare -A BIN
while read -r path; do
  n=$(basename "$path"); n=${n%%-*}; BIN[$n]=$path
done < <(taskset -c ${CORES// /,} cargo test -p lpddr2 --release --features mutation -j2 --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ "${#BIN[@]}" -gt 3 ] || { echo "no test binaries"; exit 1; }

# run <core> <spec> <binary-name>: appends failing test names to RES; sets APPLIED=1 when the marker fired (called directly, never in a subshell)
run() {
  local core=$1 spec=$2 b=$3
  local out rc
  rm -f "$MARK.$core"
  out=$(LPDDR2_MUTATE="$spec" LPDDR2_MUTATE_MARK="$MARK.$core" timeout "${PERMUT_TIMEOUT:-900}" taskset -c "$core" "${BIN[$b]}" --test-threads=1 2>&1)
  rc=$?
  [ $rc != 0 ] && ! grep -q '\.\.\. FAILED' <<<"$out" && RES+="$b::exit$rc"$'\n'
  [ -e "$MARK.$core" ] && APPLIED=1
  RES+=$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | sed 's/test \(.*\) \.\.\. FAILED/\1/' | sed "s/^/$b::/")$'\n'
}

one() {
  local core=$1 label=$2 spec=$3 delta=$4
  local full="$spec:$delta"
  local b k
  APPLIED=0; RES=""
  for b in "${!BIN[@]}"; do
    case $b in chk*) run "$core" "$full" "$b" ;; esac
  done
  k=$(grep -v '^$' <<<"$RES")
  if [ -n "$k" ]; then echo -e "$label\t$full\tkilled\t$(tr '\n' ' ' <<<"$k")"; return; fi
  RES=""
  for b in "${!BIN[@]}"; do
    case $b in chk*) continue ;; esac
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
    if [ -n "${LABEL_FILTER:-}" ] && ! grep -Eq "$LABEL_FILTER" <<<"$label"; then continue; fi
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
