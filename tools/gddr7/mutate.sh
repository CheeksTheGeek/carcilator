#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the GDDR7 checker (crates/gddr7 src/mutation.rs). For every limit in mutation-targets.txt and each direction (+1 / -1) it runs the
# CHK suite (stage 1: tests/chk.rs `chk_every_rule`), and when that passes the other suites (stage 2: features, smoke, lfsr, ird), with GDDR7_MUTATE set, and
# records killed / survived / n/a (the mutated value was never read: the limit does not exist in any tested configuration).
#
#   tools/gddr7/mutate.sh <out.tsv> [targets.txt] [parallel jobs, default 12]
#   Env: CARGO_TARGET_DIR (outside the repository), CPUS (default 1-15,17-31). Output: label, spec:delta, status, killed-by.
set -u
OUT=${1:?out file}
TARGETS=${2:-$(dirname "$0")/mutation-targets.txt}
JOBS=${3:-12}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
CPUS=${CPUS:-1-15,17-31}
cd "$(dirname "$0")/../.."
declare -A BIN
while read -r path; do
  n=$(basename "$path"); n=${n%%-*}; BIN[$n]=$path
done < <(taskset -c "$CPUS" cargo test -j2 -p gddr7 --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ "${#BIN[@]}" -gt 3 ] || { echo "no test binaries"; exit 1; }
export CHK=${BIN[chk]} FEAT=${BIN[features]} SMOKE=${BIN[smoke]} LFSR=${BIN[lfsr]} IRD=${BIN[ird]} OUTDIR=$(mktemp -d "${TMPDIR:-/mnt/bulk/carc-scratch-models/gd7}/mut.XXXXXX") CPUS

one() {
  local label=$1 spec=$2 delta=$3 full mark out rc killed=""
  full="$spec:$delta"
  mark=$OUTDIR/$label.$delta.mark
  rm -f "$mark"
  out=$(GDDR7_MUTATE="$full" GDDR7_MUTATE_MARK="$mark" timeout 900 taskset -c "$CPUS" "$CHK" chk_every_rule --exact 2>&1); rc=$?
  if [ $rc != 0 ]; then
    killed=$(grep -o "panicked at [^ ]*\|^tests\?[^ ]* \.\.\. FAILED\|[A-Za-z(]*[A-Za-z)]*: \(NOT reported\|reported AT\)" <<<"$out" | head -1)
    [ -z "$killed" ] && killed="chk exit $rc"
    echo -e "$label\t$full\tkilled\tchk: $(grep -m1 -E 'NOT reported|reported AT|panicked' <<<"$out" | tr '\t' ' ' | cut -c1-160)"
    return
  fi
  for b in "$FEAT" "$SMOKE" "$LFSR" "$IRD"; do
    out=$(GDDR7_MUTATE="$full" GDDR7_MUTATE_MARK="$mark" timeout 900 taskset -c "$CPUS" "$b" 2>&1); rc=$?
    if [ $rc != 0 ]; then
      echo -e "$label\t$full\tkilled-stage2\t$(basename "$b"): $(grep -m1 -E 'FAILED|panicked' <<<"$out" | tr '\t' ' ' | cut -c1-160)"
      return
    fi
  done
  if [ -e "$mark" ]; then echo -e "$label\t$full\tsurvived\t"; else echo -e "$label\t$full\tna\t"; fi
}
export -f one

: >"$OUT"
while IFS='|' read -r label spec; do
  case $label in '#'*|'') continue ;; esac
  for delta in ${DELTAS:-+1 -1}; do echo "$label $spec $delta"; done
done <"$TARGETS" | xargs -P "$JOBS" -L 1 bash -c 'one "$0" "$1" "$2"' >>"$OUT"
sort -o "$OUT" "$OUT"
rm -rf "$OUTDIR"
echo "killed $(grep -c -P '\tkilled\t' "$OUT") killed-stage2 $(grep -c -P '\tkilled-stage2\t' "$OUT") survived $(grep -c -P '\tsurvived\t' "$OUT") na $(grep -c -P '\tna\t' "$OUT") of $(wc -l <"$OUT")"
