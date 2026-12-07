#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the USB4 rule checker (crates/usb4/src/mutation.rs). Mutants:
#   * every numeric limit hooked with `lim("<name>", ..)` / `limu("<name>", ..)` in crates/usb4/src, shifted by +1 and -1 (in the unit of the limit: ps, symbols, MTPs, counts),
#   * every rule of docs/ref/usb4/rules.md switched off (`off:<id>`: the checker drops every report of the rule).
# Every test binary runs under `prlimit --as=8589934592 -- timeout 900`: a cap or timeout kill is a non-zero exit and counts as killed (the un-mutated run of every binary under the same wrapper must pass: checked first).
# A mutant is killed when any test binary of the crate fails with USB4_MUTATE set, `survived` when all pass although the mutated code ran (USB4_MUTATE_MARK), `na` when no test reached it.
#
#   tools/usb4/mutate.sh <out.tsv> [worker core list, default "1 2"]
#   CARGO_TARGET_DIR must point outside the repository. Output: label, mutant, status, killed-by.
set -u
OUT=${1:?out file}
CORES=${2:-"1 2"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
cd "$(dirname "$0")/../.."
BINS=()
while read -r path; do BINS+=("$path"); done < <(cargo test -p usb4 --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
# the suites that kill most mutants first
mapfile -t BINS < <(printf '%s\n' "${BINS[@]}" | awk '{ n=$0; sub(/.*\//, "", n); p = (n ~ /^(boundary|negatives)-/) ? 0 : 1; print p " " $0 }' | sort -s -k1,1n | cut -d' ' -f2-)
[ "${#BINS[@]}" -ge 8 ] || { echo "no test binaries (${#BINS[@]})"; exit 1; }
# the un-mutated binaries must pass under the very wrapper the mutants run under, or every mutant would be "killed" by the cap
for b in "${BINS[@]}"; do
  if ! prlimit --as=8589934592 -- timeout 900 taskset -c "${CORES%% *}" "$b" --test-threads=1 > /dev/null 2>&1; then
    echo "un-mutated $(basename "$b") fails under the prlimit/timeout wrapper: the mutation result would be meaningless"; exit 1
  fi
done
MARKDIR=$(mktemp -d "${TMPDIR:-/mnt/bulk/carc-scratch-models/usb4tr}/mark.XXXXXX")

mapfile -t LIMS < <(grep -rhoE 'limu?\("[A-Za-z_0-9]+"' crates/usb4/src | sed -E 's/limu?\("//; s/"//' | sort -u)
mapfile -t RULES < <(grep -oE '^\| U4-[A-Z]+[0-9]+ ' docs/ref/usb4/rules.md | tr -d '| ')
echo "limits: ${#LIMS[@]}, rules: ${#RULES[@]}, test binaries: ${#BINS[@]}" >&2

# run one mutant on one core: prints "<status>\t<killed by>"
one() {
  local core=$1 spec=$2 mark=$3 b killed=""
  rm -f "$mark"
  for b in "${BINS[@]}"; do
    if ! USB4_MUTATE="$spec" USB4_MUTATE_MARK="$mark" prlimit --as=8589934592 -- timeout 900 taskset -c "$core" "$b" --test-threads=1 > "$mark.out" 2>&1; then
      killed="$(basename "$b" | sed 's/-[0-9a-f]*$//')"
      killed="$killed:$(grep -m1 -o 'test [^ ]* \.\.\. FAILED' "$mark.out" | sed 's/test \(.*\) \.\.\. FAILED/\1/')"
      break
    fi
  done
  if [ -n "$killed" ]; then printf 'killed\t%s\n' "$killed"
  elif [ -e "$mark" ]; then printf 'survived\t\n'
  else printf 'na\t\n'; fi
}

MUT=()
for l in "${LIMS[@]}"; do MUT+=("$l:+1" "$l:-1"); done
for r in "${RULES[@]}"; do MUT+=("off:$r"); done

: > "$OUT"
i=0
declare -a CORE_ARR=($CORES)
nc=${#CORE_ARR[@]}
for m in "${MUT[@]}"; do
  core=${CORE_ARR[$((i % nc))]}
  ( res=$(one "$core" "$m" "$MARKDIR/$i"); printf '%s\t%s\t%s\n' "$m" "${m%%:*}" "$res" >> "$OUT.$core" ) &
  i=$((i+1))
  while [ "$(jobs -rp | wc -l)" -ge "$nc" ]; do wait -n; done
done
wait
cat "$OUT".* | sort > "$OUT"
rm -f "$OUT".* ; rm -rf "$MARKDIR"
echo "mutants: $(wc -l < "$OUT"), killed: $(grep -c $'\tkilled\t' "$OUT"), survived: $(grep -c $'\tsurvived\t' "$OUT"), na: $(grep -c $'\tna\t' "$OUT")"
