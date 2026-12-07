#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the ufs rule checkers (crates/ufs, feature `mutation`). Mutants:
#   * every numeric limit hooked with `lim("<name>", ..)` in crates/ufs/src, shifted by +1 and -1,
#   * every rule of docs/ref/ufs/rules.md switched off (`off:<id>`: the checkers drop every report of the rule).
# A mutant is killed when any test binary of the crate fails with UFS_MUTATE set, `survived` when all pass although the mutated code ran
# (UFS_MUTATE_MARK), `na` when no test reached it. A survivor must be listed in tools/ufs/mutation-explained.tsv with its reason (an
# equivalent mutant); the run fails on any unexplained one ("unexplained: 0").
#   tools/ufs/mutate.sh <out.tsv> [worker core list, default "1 2"]
#   CARGO_TARGET_DIR must point outside the repository. Output: mutant, status, killed-by.
set -u
OUT=${1:?out file}
CORES=${2:-"1 2"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
cd "$(dirname "$0")/../.."
HERE=$(pwd)
BINS=()
while read -r path; do BINS+=("$path"); done < <(cargo test -p ufs --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ "${#BINS[@]}" -ge 3 ] || { echo "no test binaries (${#BINS[@]})"; exit 1; }
MARKDIR=$(mktemp -d "${TMPDIR:-/mnt/bulk/carc-scratch-models/ufs/tmp}/mark.XXXXXX")
mapfile -t LIMS < <(grep -rhoE 'lim\("[A-Za-z_0-9]+"' crates/ufs/src | sed -E 's/lim\("//; s/"//' | sort -u)
mapfile -t RULES < <(grep -oE '^\| (UFS|HCI)-[A-Z]+[0-9]+ ' docs/ref/ufs/rules.md | tr -d '| ')
echo "limits: ${#LIMS[@]}, rules: ${#RULES[@]}, test binaries: ${#BINS[@]}" >&2

# one mutant on one core: prints "<status>\t<killed by>"
one() {
  local core=$1 spec=$2 mark=$3 b killed=""
  rm -f "$mark"
  for b in "${BINS[@]}"; do
    UFS_MUTATE="$spec" UFS_MUTATE_MARK="$mark" prlimit --as=8589934592 -- timeout 900 taskset -c "$core" "$b" --test-threads=1 --skip 20_seeds > "$mark.out" 2>&1
    rc=$?
    if [ $rc -ne 0 ]; then
      killed="$(basename "$b" | sed 's/-[0-9a-f]*$//')"
      name="$(grep -m1 -o 'test [^ ]* \.\.\. FAILED' "$mark.out" | sed 's/test \(.*\) \.\.\. FAILED/\1/')"
      # a test binary that ended by the timeout, the memory cap or a signal is not a kill by a test
      if [ $rc -eq 124 ] || [ $rc -ge 128 ] || [ -z "$name" ]; then printf 'timeout\t%s rc=%s\n' "$killed" "$rc"; return; fi
      killed="$killed:$name"
      break
    fi
  done
  if [ -n "$killed" ]; then printf 'killed\t%s\n' "$killed"
  elif [ -e "$mark" ]; then printf 'survived\t\n'
  else printf 'na\t\n'; fi
}

MUTANTS=()
for l in "${LIMS[@]}"; do MUTANTS+=("$l:+1" "$l:-1"); done
for r in "${RULES[@]}"; do MUTANTS+=("off:$r"); done
read -r -a CORE_ARR <<< "$CORES"
ncores=${#CORE_ARR[@]}
: > "$OUT"
i=0
for m in "${MUTANTS[@]}"; do
  core=${CORE_ARR[$((i % ncores))]}
  i=$((i + 1))
  (
    res=$(one "$core" "$m" "$MARKDIR/$i")
    printf '%s\t%s\n' "$m" "$res" >> "$OUT.part"
  ) &
  if [ $((i % ncores)) -eq 0 ]; then wait; fi
done
wait
sort "$OUT.part" > "$OUT"; rm -f "$OUT.part"
total=$(wc -l < "$OUT"); killed=$(grep -c $'\tkilled\t' "$OUT"); surv=$(grep -c $'\tsurvived\t' "$OUT"); na=$(grep -c $'\tna\t' "$OUT")
echo "mutants: $total, killed: $killed, survived: $surv, not reached: $na"
unexplained=0
while IFS=$'\t' read -r label status _; do
  [ "$status" = killed ] && continue
  if ! grep -q "^$label	" "$HERE/tools/ufs/mutation-explained.tsv" 2>/dev/null; then echo "UNEXPLAINED $status: $label"; unexplained=$((unexplained+1)); fi
done < "$OUT"
echo "unexplained: $unexplained"
[ "$unexplained" = 0 ]
