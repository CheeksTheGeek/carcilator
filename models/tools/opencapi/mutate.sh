#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the opencapi rule checkers (crates/opencapi, feature `mutation`). Mutants:
#   * every numeric limit hooked with `lim("<name>", ..)` / `limu("<name>", ..)` in crates/opencapi/src, shifted by +1 and -1,
#   * every rule of docs/ref/opencapi/rules.md switched off (`off:<id>`: the checker drops every report of the rule).
# A mutant is killed when any test binary of the crate fails with OPENCAPI_MUTATE set, `survived` when all pass although the mutated code ran
# (OPENCAPI_MUTATE_MARK), `na` when no test reached it. A survivor must be listed in tools/opencapi/mutation-explained.tsv with its reason (an
# equivalent mutant); the run fails on any unexplained one ("unexplained: 0").
#   tools/opencapi/mutate.sh <out.tsv> [worker core list, default "1 2 3 4 5 6 7 8"; at most 8 workers]
#   CARGO_TARGET_DIR must point outside the repository. Output: mutant, status, killed-by. Every test runs under prlimit --as=8 GiB and timeout.
set -u
OUT=${1:?out file}
CORES=${2:-"1 2 3 4 5 6 7 8"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
read -r -a CORE_ARR <<< "$CORES"
[ "${#CORE_ARR[@]}" -le 8 ] || { echo "at most 8 workers per lane"; exit 2; }
cd "$(dirname "$0")/../.."
HERE=$(pwd)
export PATH=/root/.cargo/bin:$PATH CARGO_PROFILE_RELEASE_DEBUG=0
BINS=()
while read -r path; do BINS+=("$path"); done < <(taskset -c 1-15,17-31 cargo test -p opencapi --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ "${#BINS[@]}" -ge 5 ] || { echo "no test binaries (${#BINS[@]})"; exit 1; }
# the cheap test binaries first: a killed mutant stops at the first failing binary (the unit tests of the lib and doc tests do not matter)
SORTED=()
for n in rules_flit rules_train phy_rules phy_codec pm_rules tl_rules catalogue clean faults tl_faults tl_exchange phy_link pm_link pm_quick sweep; do
  for b in "${BINS[@]}"; do [ "$(basename "$b" | sed 's/-[0-9a-f]*$//')" = "$n" ] && SORTED+=("$b"); done
done
BINS=("${SORTED[@]}")
MARKDIR=$(mktemp -d "${TMPDIR:-/mnt/bulk/carc-scratch-models/ocapi2/tmp}/mark.XXXXXX")
mapfile -t LIMS < <(grep -rhoE 'limu?\("[A-Za-z_0-9]+"' crates/opencapi/src | sed -E 's/limu?\("//; s/"//' | sort -u)
mapfile -t RULES < <(grep -oE '^\| OC-(DL|TL)-[0-9]+ ' docs/ref/opencapi/rules.md | tr -d '| ')
echo "limits: ${#LIMS[@]}, rules: ${#RULES[@]}, test binaries: ${#BINS[@]}" >&2

# one mutant on one core: prints "<status>\t<killed by>"
one() {
  local core=$1 spec=$2 mark=$3 b killed=""
  rm -f "$mark"
  for b in "${BINS[@]}"; do
    if ! OPENCAPI_MUTATE="$spec" OPENCAPI_MUTATE_MARK="$mark" prlimit --as=8589934592 -- timeout 900 taskset -c "$core" "$b" --test-threads=1 > "$mark.out" 2>&1; then
      killed="$(basename "$b" | sed 's/-[0-9a-f]*$//')"
      killed="$killed:$(grep -m1 -o 'test [^ ]* \.\.\. FAILED' "$mark.out" | sed 's/test \(.*\) \.\.\. FAILED/\1/')"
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
ncores=${#CORE_ARR[@]}
: > "$OUT.part"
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
rm -rf "$MARKDIR"
total=$(wc -l < "$OUT"); killed=$(grep -c $'\tkilled\t' "$OUT"); surv=$(grep -c $'\tsurvived\t' "$OUT"); na=$(grep -c $'\tna\t' "$OUT")
echo "mutants: $total, killed: $killed, survived: $surv, not reached: $na"
unexplained=0
while IFS=$'\t' read -r label status _; do
  [ "$status" = killed ] && continue
  if ! grep -q "^$label	" "$HERE/tools/opencapi/mutation-explained.tsv" 2>/dev/null; then echo "UNEXPLAINED $status: $label"; unexplained=$((unexplained+1)); fi
done < "$OUT"
echo "unexplained: $unexplained"
[ "$unexplained" = 0 ]
